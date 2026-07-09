use std::path::Path;

use crate::ai_dev_fs::layout::AiDevLayout;
use crate::ai_dev_fs::markdown::write_markdown_if_missing;
use crate::ai_dev_fs::templates::source_of_truth_templates;

pub fn initialize_source_of_truth(project_root: &Path) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let source_dir = layout.source_of_truth_dir();

    for template in source_of_truth_templates() {
        write_markdown_if_missing(&source_dir.join(template.file_name), template.contents)?;
    }

    Ok(())
}
