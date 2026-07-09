use serde_json::json;
use workbench_api::domain::decision::DecisionStatus;
use workbench_api::domain::demand::DemandStatus;
use workbench_api::domain::evidence::EvidenceStatus;
use workbench_api::domain::ids::{DemandId, ProjectId};
use workbench_api::domain::loop_contract::{
    ContractReadiness, DecisionBoundary, LoopContractStatus,
};
use workbench_api::domain::run::RunStatus;
use workbench_api::domain::task::TaskStatus;

#[test]
fn ids_serialize_as_stable_strings() {
    let project_id = ProjectId::new("project_123");
    let demand_id = DemandId::new("demand_123");

    assert_eq!(
        serde_json::to_value(project_id).unwrap(),
        json!("project_123")
    );
    assert_eq!(
        serde_json::to_value(demand_id).unwrap(),
        json!("demand_123")
    );
}

#[test]
fn statuses_serialize_as_snake_case_contract_values() {
    assert_eq!(
        serde_json::to_value(DemandStatus::Draft).unwrap(),
        json!("draft")
    );
    assert_eq!(
        serde_json::to_value(LoopContractStatus::Confirmed).unwrap(),
        json!("confirmed")
    );
    assert_eq!(
        serde_json::to_value(TaskStatus::Blocked).unwrap(),
        json!("blocked")
    );
    assert_eq!(
        serde_json::to_value(RunStatus::Running).unwrap(),
        json!("running")
    );
    assert_eq!(
        serde_json::to_value(EvidenceStatus::Passed).unwrap(),
        json!("passed")
    );
    assert_eq!(
        serde_json::to_value(DecisionStatus::Open).unwrap(),
        json!("open")
    );
}

#[test]
fn contract_readiness_defaults_to_no_execution_authority() {
    let readiness = ContractReadiness::default();
    let boundary = DecisionBoundary::default();

    assert!(!readiness.ready_for_confirmation());
    assert!(!boundary.allows_execution);
}
