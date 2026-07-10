use std::net::SocketAddr;
use std::path::PathBuf;
use workbench_api::config::WorkbenchConfig;

#[test]
fn default_config_uses_local_bind_and_ignored_database_path() {
    let config = WorkbenchConfig::default();

    assert_eq!(
        config.bind_addr,
        "127.0.0.1:4317".parse::<SocketAddr>().unwrap()
    );
    assert_eq!(config.database_path, PathBuf::from("data/workbench.db"));
    assert_eq!(config.web_origin, "http://127.0.0.1:5173");
}
