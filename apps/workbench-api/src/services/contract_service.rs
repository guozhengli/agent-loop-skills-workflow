use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot};
use crate::db::repositories::{DemandRepository, LoopContractRepository, SourceOfTruthRepository};
use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId};
use crate::domain::loop_contract::LoopContractReview;

#[derive(Clone)]
pub struct ContractService {
    contracts: LoopContractRepository,
    demands: DemandRepository,
    snapshots: SourceOfTruthRepository,
}

impl ContractService {
    pub fn new(db: Database) -> Self {
        Self {
            contracts: LoopContractRepository::new(db.clone()),
            demands: DemandRepository::new(db.clone()),
            snapshots: SourceOfTruthRepository::new(db),
        }
    }

    pub fn list_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<Vec<LoopContractReview>, DbError> {
        let mut reviews = self.contracts.list_reviews_for_demand(demand_id)?;
        if reviews.is_empty() {
            return Ok(reviews);
        }
        let files_are_current = self.execution_files_are_current(demand_id)?;
        for review in &mut reviews {
            review.execution_authorized &= files_are_current;
        }
        Ok(reviews)
    }

    pub fn confirm(&self, contract_id: &LoopContractId) -> Result<LoopContractReview, DbError> {
        let contract = self.contracts.find(contract_id)?.ok_or(DbError::NotFound)?;
        if !self
            .contracts
            .is_generated_by_completed_discovery(contract_id)?
        {
            return Err(DbError::DiscoveryGateNotSatisfied);
        }
        if !self.execution_files_are_current(&contract.demand_id)? {
            return Err(DbError::StaleContractBinding);
        }
        self.contracts.confirm(contract_id)?;
        let mut review = self
            .contracts
            .review(contract_id)?
            .ok_or(DbError::NotFound)?;
        review.execution_authorized = true;
        Ok(review)
    }

    fn execution_files_are_current(&self, demand_id: &DemandId) -> Result<bool, DbError> {
        let snapshot = self
            .snapshots
            .find_current_for_demand(demand_id)?
            .ok_or(DbError::StaleContractBinding)?;
        let project = self
            .demands
            .project_for_demand(demand_id)?
            .ok_or(DbError::NotFound)?;
        Ok(
            verify_snapshot(&project.root_path, &snapshot).unwrap_or(false)
                && current_projection_matches(&project.root_path, &snapshot).unwrap_or(false),
        )
    }
}
