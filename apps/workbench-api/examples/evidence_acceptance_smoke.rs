#![cfg(unix)]

use std::env;
use std::error::Error;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::http::HeaderValue;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use uuid::Uuid;

use workbench_api::agent::adapter::{AdapterAvailabilityStatus, AgentAdapter};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::codex_reviewer::{CodexCliReviewer, CodexCliReviewerConfig};
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, ProjectRepository, SystemLoopPolicyRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, RunId, TaskId};
use workbench_api::domain::loop_contract::TaskLoopContractTerms;
use workbench_api::orchestration::reviewer::ReviewError;
use workbench_api::orchestration::runtime::{
    RunCancellation, RuntimeCapabilities, RuntimeError, TaskRuntimeBundle, TaskRuntimeFactory,
};
use workbench_api::policies::demand_discovery;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;
use workbench_api::services::project_service::ProjectService;
use workbench_api::verification::runner::LocalVerificationRunner;

const BIND_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4317);
const WEB_ORIGIN: &str = "http://127.0.0.1:5173";
const CHECKER_EVIDENCE_PLACEHOLDER: &str = "__RUN_TEST_OUTPUT_PATH__";

#[derive(Clone, Copy)]
enum Scenario {
    Accept,
    ChangeRequested,
}

impl Scenario {
    fn parse(value: &str) -> Result<Self, Box<dyn Error>> {
        match value {
            "accept" => Ok(Self::Accept),
            "change-requested" => Ok(Self::ChangeRequested),
            _ => Err(invalid_input(
                "scenario must be exactly 'accept' or 'change-requested'",
            )),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Accept => "Accept",
            Self::ChangeRequested => "Change requested",
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let arguments = env::args().collect::<Vec<_>>();
    if arguments.len() != 2 {
        return Err(invalid_input(
            "usage: cargo run --example evidence_acceptance_smoke -- <accept|change-requested>",
        ));
    }
    let scenario = Scenario::parse(&arguments[1])?;
    let SeededWorkbench { _temp, state } = seed_workbench(scenario)?;
    let listener = TcpListener::bind(BIND_ADDR).await?;
    let write_token = Uuid::new_v4().simple().to_string();
    let state = AppState::with_runtime_factory(
        state.db,
        write_token.clone(),
        HeaderValue::from_static(WEB_ORIGIN),
        state.factory,
    )?;

    println!("Workbench URL: {WEB_ORIGIN}#workbench_token={write_token}");
    axum::serve(listener, build_router_with_state(state)).await?;
    drop(_temp);
    Ok(())
}

struct SeededWorkbench {
    _temp: TempDir,
    state: SeededState,
}

struct SeededState {
    db: Database,
    factory: Arc<dyn TaskRuntimeFactory>,
}

fn seed_workbench(scenario: Scenario) -> Result<SeededWorkbench, Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    create_rust_project(&project_root)?;

    let db = Database::open(&temp.path().join("workbench.db"))?;
    let discovery_policy = demand_discovery::bundled_policy()?;
    SystemLoopPolicyRepository::new(db.clone()).upsert(&discovery_policy)?;

    let project = ProjectService::new(ProjectRepository::new(db.clone())).register_project(
        &format!("Evidence acceptance smoke: {}", scenario.label()),
        &project_root,
    )?;
    PolicyAcknowledgementRepository::new(db.clone())
        .acknowledge(&project.id, &discovery_policy.reference())?;
    let demand = DemandRepository::new(db.clone()).create(
        &project.id,
        &format!("{} evidence acceptance path", scenario.label()),
        "Run one bounded backend-only task and review its deterministic evidence",
    )?;

    let discovery = DiscoveryService::new(db.clone());
    let session =
        discovery.create_session(&project.id, &demand.id, &discovery_policy.reference())?;
    complete_discovery(&discovery, &session.id)?;

    let plan = DeliveryPlanRepository::new(db.clone())
        .find_for_session(&session.id)?
        .ok_or_else(|| invalid_data("completed Discovery did not produce a delivery plan"))?;
    let contract_id = plan
        .contract_ids
        .first()
        .cloned()
        .ok_or_else(|| invalid_data("completed Discovery did not produce a Loop Contract"))?;
    ContractService::new(db.clone()).confirm(&contract_id)?;
    let contract = LoopContractRepository::new(db.clone())
        .review(&contract_id)?
        .ok_or_else(|| invalid_data("confirmed Loop Contract is not readable"))?;
    if !contract.execution_authorized || contract.terms.verification_commands != ["cargo test"] {
        return Err(invalid_data(
            "smoke contract must authorize execution with backend-only cargo test verification",
        ));
    }

    let checker_response = temp.path().join("checker-response.json");
    let checker_response_template =
        serde_json::to_string_pretty(&checker_response_for(&contract.terms))?;
    let executable = temp.path().join("fake-codex");
    write_executable(&executable, fake_codex_script().as_bytes())?;
    let factory = Arc::new(DeterministicRuntimeFactory::new(
        db.clone(),
        executable,
        checker_response,
        checker_response_template,
        contract.task_id,
    ));

    Ok(SeededWorkbench {
        _temp: temp,
        state: SeededState { db, factory },
    })
}

#[derive(Clone)]
struct DeterministicRuntimeFactory {
    db: Database,
    maker_config: CodexCliConfig,
    checker_config: CodexCliReviewerConfig,
    checker_response_path: PathBuf,
    checker_response_template: String,
    task_id: TaskId,
}

impl DeterministicRuntimeFactory {
    fn new(
        db: Database,
        executable: PathBuf,
        checker_response_path: PathBuf,
        checker_response_template: String,
        task_id: TaskId,
    ) -> Self {
        Self {
            db,
            maker_config: CodexCliConfig {
                executable: executable.clone(),
                availability_timeout: Duration::from_secs(2),
                planning_timeout: Duration::from_secs(5),
                execution_timeout: Duration::from_secs(10),
                max_output_bytes: 64 * 1024,
            },
            checker_config: CodexCliReviewerConfig {
                executable,
                timeout: Duration::from_secs(5),
                max_output_bytes: 64 * 1024,
            },
            checker_response_path,
            checker_response_template,
            task_id,
        }
    }
}

impl TaskRuntimeFactory for DeterministicRuntimeFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        let maker = CodexCliAdapter::new(self.maker_config.clone());
        let availability = maker.check_available()?;
        let ready = availability.status == AdapterAvailabilityStatus::Available;
        Ok(RuntimeCapabilities {
            adapter_kind: maker.kind().to_string(),
            maker_available: ready,
            verifier_available: true,
            checker_available: ready,
        })
    }

    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let evidence_ref = format!(
            ".ai-dev/evidence/{}/{}/test-output.md",
            self.task_id, run_id
        );
        let checker_response = self
            .checker_response_template
            .replace(CHECKER_EVIDENCE_PLACEHOLDER, &evidence_ref);
        fs::write(&self.checker_response_path, checker_response)
            .map_err(|error| RuntimeError::Review(ReviewError::Runtime(error.to_string())))?;
        Ok(TaskRuntimeBundle {
            maker: Box::new(CodexCliAdapter::new(self.maker_config.clone())),
            verifier: Box::new(LocalVerificationRunner::new(self.db.clone())),
            checker: Box::new(CodexCliReviewer::new(self.checker_config.clone())),
            cancellation: RunCancellation::noop(),
        })
    }
}

fn create_rust_project(project_root: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(project_root.join("src"))?;
    fs::write(
        project_root.join("Cargo.toml"),
        "[package]\nname = \"evidence-acceptance-smoke\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )?;
    fs::write(
        project_root.join("Cargo.lock"),
        "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"evidence-acceptance-smoke\"\nversion = \"0.1.0\"\n",
    )?;
    fs::write(
        project_root.join("src/lib.rs"),
        "pub fn ready() -> bool { true }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn backend_fixture_is_ready() {\n        assert!(super::ready());\n        assert!(include_str!(\"../README.md\").contains(\"accepted vertical slice\"));\n    }\n}\n",
    )?;
    fs::write(project_root.join("README.md"), "before\n")?;
    Ok(())
}

fn complete_discovery(
    service: &DiscoveryService,
    session_id: &DiscoverySessionId,
) -> Result<(), Box<dyn Error>> {
    service.transition(session_id, DiscoverySessionStatus::Clarifying)?;
    service.transition(session_id, DiscoverySessionStatus::Drafting)?;
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        service.resolve_domain(session_id, domain, DiscoveryDomainResolution::confirmed())?;
    }
    for gate in REQUIRED_READINESS_GATES {
        service.record_readiness_gate(session_id, gate, "validated by the smoke scenario")?;
    }
    service.transition(session_id, DiscoverySessionStatus::ReviewReady)?;
    for checkpoint in [
        DiscoveryCheckpoint::ScopeConfirmation,
        DiscoveryCheckpoint::DesignConfirmation,
    ] {
        let subject = service.confirmation_subject(session_id, checkpoint)?;
        service.record_user_confirmation(session_id, checkpoint, subject)?;
    }
    service.transition(
        session_id,
        DiscoverySessionStatus::AwaitingFreezeConfirmation,
    )?;
    let subject = service.confirmation_subject(
        session_id,
        DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
    )?;
    service.record_user_confirmation(
        session_id,
        DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        subject,
    )?;
    service.freeze_source_of_truth(session_id)?;
    service.transition(session_id, DiscoverySessionStatus::PlanningTasks)?;
    service.create_delivery_plan(
        session_id,
        NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
            "Codex-backed evidence slice",
            "Deliver one bounded and independently checked task",
            vec!["README contains the accepted completion marker"],
            vec![NewDiscoveryTask::new(
                "Implement the vertical slice marker",
                "Update only the confirmed README marker and prove it with cargo test",
                "Close the bounded Codex-backed task loop",
            )],
        )]),
    )?;
    service.transition(session_id, DiscoverySessionStatus::AwaitingPlanConfirmation)?;
    let subject =
        service.confirmation_subject(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)?;
    service.record_user_confirmation(
        session_id,
        DiscoveryCheckpoint::DeliveryPlanConfirmation,
        subject,
    )?;
    service.generate_task_contract_drafts(session_id)?;
    service.record_discovery_evidence(
        session_id,
        "final_discovery_report",
        "All fixed discovery outputs and decision boundaries are confirmed",
        json!({}),
    )?;
    service.complete_discovery(session_id)?;
    Ok(())
}

fn checker_response_for(terms: &TaskLoopContractTerms) -> Value {
    json!({
        "status": "approved",
        "summary": "The isolated implementation and deterministic verification satisfy the confirmed contract",
        "findings": [],
        "criterion_results": terms.success_criteria.iter().map(|criterion| json!({
            "criterion": criterion,
            "satisfied": true,
            "evidence_refs": ["README.md"],
        })).collect::<Vec<_>>(),
        "evidence_results": terms.evidence_required.iter().map(|requirement| json!({
            "requirement": requirement,
            "satisfied": true,
            "evidence_refs": [CHECKER_EVIDENCE_PLACEHOLDER],
        })).collect::<Vec<_>>(),
    })
}

fn write_executable(path: &Path, body: &[u8]) -> Result<(), Box<dyn Error>> {
    fs::write(path, body)?;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

fn fake_codex_script() -> &'static str {
    r#"#!/bin/sh
set -eu
if [ "${1:-}" = "--version" ]; then
  printf 'codex-cli 0.144.1\n'
  exit 0
fi
if [ "${1:-}" = "exec" ] && [ "${2:-}" = "--help" ]; then
  printf '%s\n' '--json --output-schema --ephemeral --sandbox read-only workspace-write'
  exit 0
fi

out=''
sandbox=''
checker='false'
previous=''
for arg in "$@"; do
  if [ "$previous" = '--disable' ] && [ "$arg" = 'shell_tool' ]; then checker='true'; fi
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  if [ "$previous" = '--sandbox' ]; then sandbox="$arg"; fi
  previous="$arg"
done
cat >/dev/null

if [ "$checker" = 'true' ]; then
  grep -Fxq 'accepted vertical slice' README.md
  cp "$(dirname "$0")/checker-response.json" "$out"
  printf '%s\n' '{"type":"turn.started"}'
  exit 0
fi

if [ "$sandbox" = 'read-only' ]; then
  cat > "$out" <<'JSON'
{"goal":"Close the bounded Codex-backed task loop","current_understanding":{"scope":"README.md only"},"planned_steps":["Write the confirmed completion marker","Run the confirmed backend verification"],"expected_files":["README.md"],"requested_actions":[{"class":"modify_project_files","target":"README.md"},{"class":"run_verification","target":"cargo test"}],"verification_intent":{"command":"cargo test"},"known_uncertainty":{},"contract_clauses":["Modify product and test files required by this task"],"material_decisions":[{"decision_class":"autonomous","category":"implementation_order","decision":"Update README.md before verification","rationale":"Routine implementation order is delegated by the confirmed contract","authority_source":"contract.decision_boundary.autonomous_decisions"}]}
JSON
  printf '%s\n' '{"type":"thread.started","thread_id":"smoke-plan"}'
  printf '%s\n' '{"type":"turn.started"}'
  printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":5,"output_tokens":7}}'
  exit 0
fi

printf 'accepted vertical slice\n' > README.md
cat > "$out" <<'JSON'
{"summary":"Updated the authorized README file","change_summary":"README.md now contains the accepted vertical slice marker","completion_recommended":true}
JSON
printf '%s\n' '{"type":"thread.started","thread_id":"smoke-exec"}'
printf '%s\n' '{"type":"turn.started"}'
printf '%s\n' '{"type":"item.completed","item":{"type":"file_change","path":"README.md"}}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":8,"output_tokens":9}}'
"#
}

fn invalid_input(message: &str) -> Box<dyn Error> {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message).into()
}

fn invalid_data(message: &str) -> Box<dyn Error> {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message).into()
}
