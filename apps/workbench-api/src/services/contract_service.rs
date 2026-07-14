use crate::ai_dev_fs::execution_context::{
    confirmed_execution_authority_matches, draft_execution_authority_matches,
    write_confirmed_contract_artifact, write_draft_contract_artifact,
};
use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot};
use crate::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository, SourceOfTruthRepository,
};
use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId};
use crate::domain::loop_contract::{LoopContractReview, LoopContractStatus};
use crate::services::change_intake_materializer::ChangeIntakeMaterializer;
use crate::verification::runner::VerificationCommand;

#[derive(Clone)]
pub struct ContractService {
    contracts: LoopContractRepository,
    demands: DemandRepository,
    snapshots: SourceOfTruthRepository,
    plans: DeliveryPlanRepository,
    change_intake_materializer: ChangeIntakeMaterializer,
}

impl ContractService {
    pub fn new(db: Database) -> Self {
        Self {
            contracts: LoopContractRepository::new(db.clone()),
            demands: DemandRepository::new(db.clone()),
            snapshots: SourceOfTruthRepository::new(db.clone()),
            plans: DeliveryPlanRepository::new(db.clone()),
            change_intake_materializer: ChangeIntakeMaterializer::new(db),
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
            if !review.execution_authorized || !files_are_current {
                review.execution_authorized = false;
                continue;
            }
            let project = self
                .demands
                .project_for_demand(demand_id)?
                .ok_or(DbError::NotFound)?;
            let bundle = self
                .plans
                .execution_artifact_for_task(&review.task_id)?
                .ok_or(DbError::StaleContractBinding)?;
            review.execution_authorized =
                confirmed_execution_authority_matches(&project.root_path, &bundle).unwrap_or(false);
        }
        Ok(reviews)
    }

    pub fn confirm(&self, contract_id: &LoopContractId) -> Result<LoopContractReview, DbError> {
        let contract = self.contracts.find(contract_id)?.ok_or(DbError::NotFound)?;
        let mut replacement_authority = None;
        if !self
            .contracts
            .is_generated_by_completed_discovery(contract_id)?
        {
            let intake_id = self
                .contracts
                .replacement_change_intake_id(contract_id)?
                .ok_or(DbError::DiscoveryGateNotSatisfied)?;
            replacement_authority = Some(
                self.change_intake_materializer
                    .confirmed_replacement_authority(&intake_id)
                    .map_err(|_| DbError::StaleContractBinding)?,
            );
            let current = self
                .change_intake_materializer
                .committed_record_is_current(&intake_id)
                .map_err(|_| DbError::StaleContractBinding)?;
            if !current {
                return Err(DbError::StaleContractBinding);
            }
        }
        if !self.execution_files_are_current(&contract.demand_id)? {
            return Err(DbError::StaleContractBinding);
        }
        let project = self
            .demands
            .project_for_demand(&contract.demand_id)?
            .ok_or(DbError::NotFound)?;
        let bundle = self
            .plans
            .execution_artifact_for_task(&contract.task_id)?
            .ok_or(DbError::StaleContractBinding)?;
        let draft_projection_matches =
            draft_execution_authority_matches(&project.root_path, &bundle)?;
        let confirmed_projection_matches =
            confirmed_execution_authority_matches(&project.root_path, &bundle)?;
        if !draft_projection_matches && !confirmed_projection_matches {
            return Err(DbError::StaleContractBinding);
        }
        if contract.status == LoopContractStatus::Confirmed {
            write_confirmed_contract_artifact(&project.root_path, &bundle)?;
            let mut review = self
                .contracts
                .review(contract_id)?
                .ok_or(DbError::NotFound)?;
            review.execution_authorized = true;
            return Ok(review);
        }
        if contract.status != LoopContractStatus::Draft {
            return Err(DbError::ContractNotReady);
        }
        write_confirmed_contract_artifact(&project.root_path, &bundle)?;
        if let Err(error) = self
            .contracts
            .confirm_with_replacement_authority(contract_id, replacement_authority.as_ref())
        {
            let current = self.contracts.find(contract_id)?.ok_or(DbError::NotFound)?;
            if current.status == LoopContractStatus::Confirmed {
                write_confirmed_contract_artifact(&project.root_path, &bundle)?;
                let mut review = self
                    .contracts
                    .review(contract_id)?
                    .ok_or(DbError::NotFound)?;
                review.execution_authorized = true;
                return Ok(review);
            } else {
                write_draft_contract_artifact(&project.root_path, &bundle)?;
            }
            return Err(error);
        }
        let mut review = self
            .contracts
            .review(contract_id)?
            .ok_or(DbError::NotFound)?;
        review.execution_authorized = true;
        Ok(review)
    }

    pub fn set_verification_commands(
        &self,
        contract_id: &LoopContractId,
        commands: Vec<String>,
    ) -> Result<LoopContractReview, DbError> {
        if commands.is_empty()
            || commands
                .iter()
                .any(|command| VerificationCommand::parse(command).is_err())
        {
            return Err(DbError::ContractNotReady);
        }
        let contract = self.contracts.find(contract_id)?.ok_or(DbError::NotFound)?;
        if self
            .contracts
            .replacement_change_intake_id(contract_id)?
            .is_some()
        {
            return Err(DbError::ContractNotReady);
        }
        let previous_commands = self
            .contracts
            .review(contract_id)?
            .ok_or(DbError::NotFound)?
            .terms
            .verification_commands;
        let project = self
            .demands
            .project_for_demand(&contract.demand_id)?
            .ok_or(DbError::NotFound)?;
        self.contracts
            .set_verification_commands(contract_id, &commands)?;
        let result = (|| {
            let bundle = self
                .plans
                .execution_artifact_for_task(&contract.task_id)?
                .ok_or(DbError::StaleContractBinding)?;
            write_draft_contract_artifact(&project.root_path, &bundle)?;
            self.contracts.review(contract_id)?.ok_or(DbError::NotFound)
        })();
        if result.is_err() {
            let _ = self
                .contracts
                .set_verification_commands(contract_id, &previous_commands);
        }
        result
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
