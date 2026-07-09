use std::fs;
use std::path::Path;

pub fn write_markdown_if_missing(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    if !path.exists() {
        fs::write(path, contents)?;
    }

    Ok(())
}
