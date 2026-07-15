use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use uuid::Uuid;

pub fn publish_startup_url(
    path: Option<&Path>,
    startup_url: &str,
    writer: &mut impl Write,
) -> io::Result<()> {
    match path {
        Some(path) => write_startup_url(path, startup_url),
        None => writeln!(writer, "Workbench URL: {startup_url}"),
    }
}

pub fn write_startup_url(path: &Path, startup_url: &str) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let temporary_path = parent.join(format!(".startup-url-{}.tmp", Uuid::new_v4().simple()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary_path)?;
        file.write_all(startup_url.as_bytes())?;
        file.sync_all()?;
        fs::set_permissions(&temporary_path, fs::Permissions::from_mode(0o600))?;
        fs::rename(&temporary_path, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}
