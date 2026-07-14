#![allow(dead_code)]

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

use workbench_api::agent::adapter::{ActionClass, ActionRequest, AgentProposal, IterationResult};
use workbench_api::agent::change_intake_advisor::ChangeIntakeAdvisor;
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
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
use workbench_api::domain::ids::{DiscoverySessionId, ProjectId};
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::reviewer::{ReviewerResult, VerificationResult};
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::policies::{acceptance, demand_discovery};
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

pub(crate) struct AcceptanceFixture {
    _temp: TempDir,
    database_path: std::path::PathBuf,
    pub(crate) project_root: std::path::PathBuf,
    router: axum::Router,
    pub(crate) demand_id: String,
    task_id: String,
    run_id: String,
}

impl AcceptanceFixture {
    pub(crate) fn new(acknowledge_acceptance: bool) -> Self {
        Self::new_with_acceptance_gates(
            acknowledge_acceptance,
            acknowledge_acceptance,
            "the change satisfies the confirmed contract",
        )
    }

    pub(crate) fn new_with_change_intake_advisor(
        acknowledge_acceptance: bool,
        advisor: std::sync::Arc<dyn ChangeIntakeAdvisor>,
    ) -> Self {
        Self::new_with_gates_and_advisor(
            acknowledge_acceptance,
            acknowledge_acceptance,
            "the change satisfies the confirmed contract",
            Some(advisor),
        )
    }

    pub(crate) fn new_with_reviewer_summary(
        acknowledge_acceptance: bool,
        reviewer_summary: &str,
    ) -> Self {
        Self::new_with_acceptance_gates(
            acknowledge_acceptance,
            acknowledge_acceptance,
            reviewer_summary,
        )
    }

    pub(crate) fn new_with_acceptance_gates(
        acknowledge_acceptance_policy: bool,
        acknowledge_acceptance_presentation: bool,
        reviewer_summary: &str,
    ) -> Self {
        Self::new_with_gates_and_advisor(
            acknowledge_acceptance_policy,
            acknowledge_acceptance_presentation,
            reviewer_summary,
            None,
        )
    }

    fn new_with_gates_and_advisor(
        acknowledge_acceptance_policy: bool,
        acknowledge_acceptance_presentation: bool,
        reviewer_summary: &str,
        advisor: Option<std::sync::Arc<dyn ChangeIntakeAdvisor>>,
    ) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("project");
        std::fs::create_dir(&project_root).unwrap();
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let discovery_policy = demand_discovery::bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&discovery_policy)
            .unwrap();
        let project = ProjectRepository::new(db.clone())
            .create("Demo", &project_root)
            .unwrap();
        PolicyAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &discovery_policy.reference())
            .unwrap();
        let discovery_presentation =
            bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
                .unwrap()
                .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&discovery_presentation)
            .unwrap();
        PolicyPresentationAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &discovery_presentation.reference)
            .unwrap();
        let demand = DemandRepository::new(db.clone())
            .create(&project.id, "Demand", "Build the accepted slice")
            .unwrap();
        let discovery = DiscoveryService::new(db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &discovery_policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plan = DeliveryPlanRepository::new(db.clone())
            .find_for_session(&session.id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[0].clone();
        ContractService::new(db.clone())
            .confirm(&contract_id)
            .unwrap();
        let task_id = LoopContractRepository::new(db.clone())
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id;
        let mut maker = ScriptedFakeAdapter::new(vec![FakeIteration::new(
            AgentProposal::new(
                "Implement the bounded slice",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                .with_summary("Implemented the bounded slice")
                .with_change_summary("Created the confirmed feature")
                .recommending_completion(),
        )]);
        let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
            "all deterministic checks passed",
        )]);
        let mut checker = ScriptedReviewer::new(vec![ReviewerResult::approved(reviewer_summary)]);
        let outcome = LoopCoordinator::new(db.clone())
            .run_task(&task_id, &mut maker, &mut verifier, &mut checker)
            .unwrap();
        let acceptance_policy = acceptance::bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&acceptance_policy)
            .unwrap();
        if acknowledge_acceptance_policy {
            PolicyAcknowledgementRepository::new(db.clone())
                .acknowledge(
                    &ProjectId::new(project.id.as_str()),
                    &acceptance_policy.reference(),
                )
                .unwrap();
        }
        let acceptance_presentation = bundled_presentation("system.acceptance", "1.0.0", "zh-CN")
            .unwrap()
            .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&acceptance_presentation)
            .unwrap();
        if acknowledge_acceptance_presentation {
            PolicyPresentationAcknowledgementRepository::new(db.clone())
                .acknowledge(
                    &ProjectId::new(project.id.as_str()),
                    &acceptance_presentation.reference,
                )
                .unwrap();
        }
        let state = match advisor {
            Some(advisor) => AppState::with_change_intake_advisor(
                db,
                TOKEN.to_string(),
                ORIGIN.parse().unwrap(),
                advisor,
            )
            .unwrap(),
            None => AppState::new(db, TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap(),
        };
        Self {
            _temp: temp,
            database_path,
            project_root,
            router: build_router_with_state(state),
            demand_id: demand.id.to_string(),
            task_id: task_id.to_string(),
            run_id: outcome.run.id.to_string(),
        }
    }

    pub(crate) async fn post(&self, body: Value) -> ApiResponse {
        self.post_uri(&format!("/api/runs/{}/acceptance", self.run_id), body)
            .await
    }

    pub(crate) async fn post_feedback(&self, candidate_id: &str, body: Value) -> ApiResponse {
        self.post_uri(
            &format!("/api/knowledge-candidates/{candidate_id}/feedback"),
            body,
        )
        .await
    }

    pub(crate) async fn post_uri(&self, uri: &str, body: Value) -> ApiResponse {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(uri)
                    .header(header::ORIGIN, ORIGIN)
                    .header("x-workbench-token", TOKEN)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        ApiResponse { status, body }
    }

    pub(crate) async fn get_uri(&self, uri: &str) -> ApiResponse {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(uri)
                    .header(header::ORIGIN, ORIGIN)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        ApiResponse { status, body }
    }

    pub(crate) async fn accept(&self) -> String {
        self.post(json!({"decision": "accepted"})).await.body["knowledge_candidate_id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    pub(crate) fn connection(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.database_path).unwrap()
    }

    pub(crate) fn database(&self) -> Database {
        Database::open(&self.database_path).unwrap()
    }

    pub(crate) fn database_path(&self) -> std::path::PathBuf {
        self.database_path.clone()
    }

    pub(crate) fn task_id(&self) -> &str {
        &self.task_id
    }

    pub(crate) fn run_id(&self) -> &str {
        &self.run_id
    }

    pub(crate) fn count(&self, table: &str) -> i64 {
        self.connection()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    pub(crate) fn status(&self, table: &str) -> String {
        self.connection()
            .query_row(&format!("SELECT status FROM {table} LIMIT 1"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

pub(crate) struct ApiResponse {
    pub(crate) status: StatusCode,
    pub(crate) body: Value,
}

fn complete_discovery(service: &DiscoveryService, session_id: &DiscoverySessionId) {
    service
        .transition(session_id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::Drafting)
        .unwrap();
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        service
            .resolve_domain(session_id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }
    for gate in REQUIRED_READINESS_GATES {
        service
            .record_readiness_gate(session_id, gate, "validated")
            .unwrap();
    }
    service
        .transition(session_id, DiscoverySessionStatus::ReviewReady)
        .unwrap();
    for checkpoint in [
        DiscoveryCheckpoint::ScopeConfirmation,
        DiscoveryCheckpoint::DesignConfirmation,
    ] {
        let subject = service
            .confirmation_subject(session_id, checkpoint)
            .unwrap();
        service
            .record_user_confirmation(session_id, checkpoint, subject)
            .unwrap();
    }
    service
        .transition(
            session_id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap();
    let subject = service
        .confirmation_subject(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            subject,
        )
        .unwrap();
    service.freeze_source_of_truth(session_id).unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    service
        .create_delivery_plan(
            session_id,
            NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
                "Acceptance slice",
                "Deliver one reviewable path",
                vec!["The task produces observable evidence"],
                vec![NewDiscoveryTask::new(
                    "Implement slice",
                    "Implement only the confirmed slice",
                    "Complete the acceptance slice",
                )],
            )]),
        )
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::AwaitingPlanConfirmation)
        .unwrap();
    let subject = service
        .confirmation_subject(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            subject,
        )
        .unwrap();
    service.generate_task_contract_drafts(session_id).unwrap();
    service
        .record_discovery_evidence(
            session_id,
            "final_discovery_report",
            "All fixed outputs validated",
            json!({}),
        )
        .unwrap();
    service.complete_discovery(session_id).unwrap();
}
