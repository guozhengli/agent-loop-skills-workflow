use crate::domain::policy::SystemLoopPolicy;

use super::{acceptance, change_intake, demand_discovery};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledPolicy {
    pub policy: SystemLoopPolicy,
    pub allow_project_execution: bool,
}

pub fn bundled_policies() -> Result<Vec<SystemLoopPolicy>, PolicyRegistryError> {
    Ok(vec![
        demand_discovery::bundled_policy()?,
        acceptance::bundled_policy()?,
        change_intake::bundled_policy()?,
    ])
}

pub fn bundled_policy(
    policy_id: &str,
    version: &str,
) -> Result<Option<BundledPolicy>, PolicyRegistryError> {
    if policy_id == "system.demand-discovery" && version == "1.0.0" {
        return Ok(Some(BundledPolicy {
            policy: demand_discovery::bundled_policy()?,
            allow_project_execution: demand_discovery::bundled_rules()?.allow_project_execution,
        }));
    }
    if policy_id == "system.acceptance" && version == "1.0.0" {
        return Ok(Some(BundledPolicy {
            policy: acceptance::bundled_policy()?,
            allow_project_execution: acceptance::bundled_rules()?.allow_project_execution,
        }));
    }
    if policy_id == "system.change-intake" && version == "1.0.0" {
        return Ok(Some(BundledPolicy {
            policy: change_intake::bundled_policy()?,
            allow_project_execution: change_intake::bundled_rules()?.allow_project_execution,
        }));
    }
    Ok(None)
}

#[derive(Debug, thiserror::Error)]
pub enum PolicyRegistryError {
    #[error(transparent)]
    DemandDiscovery(#[from] demand_discovery::PolicyLoadError),
    #[error(transparent)]
    Acceptance(#[from] acceptance::PolicyLoadError),
    #[error(transparent)]
    ChangeIntake(#[from] change_intake::PolicyLoadError),
}
