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
use workbench_api::agent::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorError, ChangeIntakeAdvisorInput,
    ChangeIntakeAdvisorOutput,
};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::codex_reviewer::{CodexCliReviewer, CodexCliReviewerConfig};
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemLoopPolicyRepository, SystemPolicyPresentationRepository,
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
use workbench_api::policies::presentation::bundled_presentation;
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
            Self::Accept => "接受",
            Self::ChangeRequested => "请求变更",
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
    let state = AppState::with_runtime_factory_and_change_intake_advisor(
        state.db,
        write_token.clone(),
        HeaderValue::from_static(WEB_ORIGIN),
        state.factory,
        state.change_intake_advisor,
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
    change_intake_advisor: Arc<dyn ChangeIntakeAdvisor>,
}

fn seed_workbench(scenario: Scenario) -> Result<SeededWorkbench, Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let project_root = temp.path().join("project");
    create_rust_project(&project_root)?;

    let db = Database::open(&temp.path().join("workbench.db"))?;
    let discovery_policy = demand_discovery::bundled_policy()?;
    SystemLoopPolicyRepository::new(db.clone()).upsert(&discovery_policy)?;

    let project = ProjectService::new(ProjectRepository::new(db.clone())).register_project(
        &format!("证据与验收演示：{}", scenario.label()),
        &project_root,
    )?;
    PolicyAcknowledgementRepository::new(db.clone())
        .acknowledge(&project.id, &discovery_policy.reference())?;
    let discovery_presentation = bundled_presentation(
        &discovery_policy.policy_id,
        &discovery_policy.version,
        "zh-CN",
    )?
    .ok_or_else(|| invalid_data("需求发现中文策略展示缺失"))?;
    SystemPolicyPresentationRepository::new(db.clone()).upsert(&discovery_presentation)?;
    PolicyPresentationAcknowledgementRepository::new(db.clone())
        .acknowledge(&project.id, &discovery_presentation.reference)?;
    let demand = DemandRepository::new(db.clone()).create(
        &project.id,
        &format!("{}证据验收闭环", scenario.label()),
        "运行一个边界明确的后端任务，并检查其确定性证据与变更受理路径。",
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
    let change_intake_advisor: Arc<dyn ChangeIntakeAdvisor> = match scenario {
        Scenario::ChangeRequested => Arc::new(SmokeChangeIntakeAdvisor),
        Scenario::Accept => Arc::new(SmokeChangeIntakeAdvisor),
    };

    Ok(SeededWorkbench {
        _temp: temp,
        state: SeededState {
            db,
            factory,
            change_intake_advisor,
        },
    })
}

struct SmokeChangeIntakeAdvisor;

impl ChangeIntakeAdvisor for SmokeChangeIntakeAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let mut output: ChangeIntakeAdvisorOutput = serde_json::from_value(json!({
            "context_hash": input.context_hash,
            "summary": "建议修正已确认范围内的实现偏差。",
            "recommended_route": "implementation_correction",
            "rationale": "需求、架构、权限和决策边界均未变化，只需生成受控替代任务。",
            "impact": {
                "requirements": {"classification": "preserved", "reason": "需求保持不变。"},
                "architecture": {"classification": "preserved", "reason": "架构保持不变。"},
                "ui": {"classification": "implementation_gap", "reason": "实现需要恢复已确认界面行为。"},
                "testing": {"classification": "implementation_gap", "reason": "需要重新执行确定性验证。"},
                "permissions": {"classification": "preserved", "reason": "权限边界保持不变。"},
                "decision_boundary": {"classification": "preserved", "reason": "AI 自决策边界保持不变。"}
            },
            "preserved_items": ["需求", "架构", "权限边界", "决策边界"],
            "changed_items": ["实现", "测试证据"],
            "route_blueprints": {
                "implementation_correction": {
                    "available": true,
                    "unavailable_reason": null,
                    "blueprint": {
                        "replacement_story": {
                            "title": "修正当前实现",
                            "body": "恢复已确认行为并保留原始验收历史。",
                            "acceptance_criteria": ["原验收标准全部通过", "旧运行与证据保持不可变"]
                        },
                        "replacement_task": {
                            "title": "修正实现偏差",
                            "body": "仅修改已确认范围内的实现并补齐验证。",
                            "goal": "恢复已确认行为",
                            "verification_commands": ["cargo test"]
                        },
                        "contract_scope": {
                            "allowed_actions": ["修改实现和测试"],
                            "forbidden_actions": ["改变需求、架构、权限或历史记录"],
                            "human_decision_points": ["需要改变产品决定时停止并询问用户"]
                        }
                    }
                },
                "current_demand_change": {
                    "available": false,
                    "unavailable_reason": "当前需求没有发生实质变化。",
                    "domain_plan": null
                },
                "backlog": {
                    "available": false,
                    "unavailable_reason": "该变化不是后续增强。",
                    "draft_demand": null,
                    "requires_correction_blueprint": null
                },
                "new_demand": {
                    "available": false,
                    "unavailable_reason": "该变化不构成独立新需求。",
                    "draft_demand": null,
                    "requires_correction_blueprint": null
                }
            },
            "missing_questions": []
        }))
        .map_err(|error| ChangeIntakeAdvisorError::InvalidOutput(error.to_string()))?;
        output.context_hash = input.context_hash.clone();
        output.validate_for(&input)?;
        Ok(output)
    }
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
            "Codex 驱动的证据闭环",
            "交付一个边界明确且经过独立检查的任务",
            vec!["README 包含已确认的完成标记"],
            vec![NewDiscoveryTask::new(
                "实现垂直切片完成标记",
                "只更新已确认的 README 标记，并使用 cargo test 证明结果",
                "闭合边界明确的 Codex 驱动任务循环",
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
        "所有固定需求发现输出与决策边界均已确认",
        json!({}),
    )?;
    service.complete_discovery(session_id)?;
    Ok(())
}

fn checker_response_for(terms: &TaskLoopContractTerms) -> Value {
    json!({
        "status": "approved",
        "summary": "隔离实现与确定性验证满足已确认合同",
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
{"goal":"闭合边界明确的 Codex 驱动任务循环","current_understanding":{"scope":"仅修改 README.md"},"planned_steps":["写入已确认的完成标记","运行已确认的后端验证"],"expected_files":["README.md"],"requested_actions":[{"class":"modify_project_files","target":"README.md"},{"class":"run_verification","target":"cargo test"}],"verification_intent":{"command":"cargo test"},"known_uncertainty":{},"contract_clauses":["修改任务所需的产品与测试文件"],"material_decisions":[{"decision_class":"autonomous","category":"implementation_order","decision":"先更新 README.md 再执行验证","rationale":"已确认合同授权 AI 自行决定常规实现顺序","authority_source":"contract.decision_boundary.autonomous_decisions"}]}
JSON
  printf '%s\n' '{"type":"thread.started","thread_id":"smoke-plan"}'
  printf '%s\n' '{"type":"turn.started"}'
  printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":5,"output_tokens":7}}'
  exit 0
fi

printf 'accepted vertical slice\n' > README.md
cat > "$out" <<'JSON'
{"summary":"已更新授权范围内的 README 文件","change_summary":"README.md 现在包含已确认的垂直切片完成标记","completion_recommended":true}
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
