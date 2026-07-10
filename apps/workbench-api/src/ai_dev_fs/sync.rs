use std::path::Path;

use crate::ai_dev_fs::layout::AiDevLayout;
use crate::ai_dev_fs::markdown::write_markdown_if_missing;
use crate::ai_dev_fs::templates::source_of_truth_templates;
use crate::domain::ids::DemandId;

pub fn initialize_source_of_truth(project_root: &Path) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let source_dir = layout.source_of_truth_dir();

    for template in source_of_truth_templates() {
        write_markdown_if_missing(&source_dir.join(template.file_name), template.contents)?;
    }

    Ok(())
}

pub fn initialize_demand_source_of_truth_draft(
    project_root: &Path,
    demand_id: &DemandId,
) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let draft_dir = layout.demand_source_of_truth_draft_dir(demand_id.as_str());

    for template in source_of_truth_templates() {
        write_markdown_if_missing(&draft_dir.join(template.file_name), template.contents)?;
    }

    Ok(())
}
