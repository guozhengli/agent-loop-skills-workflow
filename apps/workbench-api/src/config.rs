use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkbenchConfig {
    pub bind_addr: SocketAddr,
    pub database_path: PathBuf,
    pub web_origin: String,
}

impl Default for WorkbenchConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4317),
            database_path: PathBuf::from("data/workbench.db"),
            web_origin: "http://127.0.0.1:5173".to_string(),
        }
    }
}
