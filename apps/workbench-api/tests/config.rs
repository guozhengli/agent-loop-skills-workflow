use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;
use workbench_api::config::WorkbenchConfig;

static ENV_LOCK: Mutex<()> = Mutex::new(());

const CONFIG_ENV_VARS: [&str; 5] = [
    "WORKBENCH_BIND_ADDR",
    "WORKBENCH_DATABASE_PATH",
    "WORKBENCH_WEB_ORIGIN",
    "WORKBENCH_STATIC_WEB_DIR",
    "WORKBENCH_STARTUP_URL_FILE",
];

#[test]
fn default_config_uses_local_bind_and_ignored_database_path() {
    let config = WorkbenchConfig::default();

    assert_eq!(
        config.bind_addr,
        "127.0.0.1:4317".parse::<SocketAddr>().unwrap()
    );
    assert_eq!(config.database_path, PathBuf::from("data/workbench.db"));
    assert_eq!(config.web_origin, "http://127.0.0.1:5173");
    assert_eq!(config.static_web_dir, None);
    assert_eq!(config.startup_url_file, None);
}

#[test]
fn environment_overrides_packaged_runtime_paths_without_guessing_home() {
    let _guard = ENV_LOCK.lock().unwrap();
    let previous = save_and_clear_config_environment();

    std::env::set_var("WORKBENCH_BIND_ADDR", "127.0.0.1:54321");
    std::env::set_var(
        "WORKBENCH_DATABASE_PATH",
        "/tmp/Application Support/Workbench/workbench.db",
    );
    std::env::set_var("WORKBENCH_WEB_ORIGIN", "http://127.0.0.1:54321");
    std::env::set_var(
        "WORKBENCH_STATIC_WEB_DIR",
        "/Applications/Workbench.app/Contents/Resources/web",
    );
    std::env::set_var(
        "WORKBENCH_STARTUP_URL_FILE",
        "/tmp/Application Support/Workbench/startup-url",
    );

    let config = WorkbenchConfig::from_environment().unwrap();

    assert_eq!(
        config.bind_addr,
        "127.0.0.1:54321".parse::<SocketAddr>().unwrap()
    );
    assert_eq!(
        config.database_path,
        PathBuf::from("/tmp/Application Support/Workbench/workbench.db")
    );
    assert_eq!(config.web_origin, "http://127.0.0.1:54321");
    assert_eq!(
        config.static_web_dir,
        Some(PathBuf::from(
            "/Applications/Workbench.app/Contents/Resources/web"
        ))
    );
    assert_eq!(
        config.startup_url_file,
        Some(PathBuf::from(
            "/tmp/Application Support/Workbench/startup-url"
        ))
    );

    restore_config_environment(previous);
}

#[test]
fn invalid_bind_override_is_reported_instead_of_panicking() {
    let _guard = ENV_LOCK.lock().unwrap();
    let previous = save_and_clear_config_environment();
    std::env::set_var("WORKBENCH_BIND_ADDR", "not-a-socket-address");

    let error = WorkbenchConfig::from_environment().unwrap_err();

    assert!(error.to_string().contains("WORKBENCH_BIND_ADDR"));
    restore_config_environment(previous);
}

fn save_and_clear_config_environment() -> Vec<(&'static str, Option<std::ffi::OsString>)> {
    CONFIG_ENV_VARS
        .iter()
        .map(|name| {
            let previous = std::env::var_os(name);
            std::env::remove_var(name);
            (*name, previous)
        })
        .collect()
}

fn restore_config_environment(previous: Vec<(&'static str, Option<std::ffi::OsString>)>) {
    for (name, value) in previous {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
}
