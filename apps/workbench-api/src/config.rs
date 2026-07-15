use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkbenchConfig {
    pub bind_addr: SocketAddr,
    pub database_path: PathBuf,
    pub web_origin: String,
    pub static_web_dir: Option<PathBuf>,
    pub startup_url_file: Option<PathBuf>,
}

impl Default for WorkbenchConfig {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4317),
            database_path: PathBuf::from("data/workbench.db"),
            web_origin: "http://127.0.0.1:5173".to_string(),
            static_web_dir: None,
            startup_url_file: None,
        }
    }
}

impl WorkbenchConfig {
    pub fn from_environment() -> Result<Self, ConfigError> {
        let mut config = Self::default();

        if let Some(value) = environment_string("WORKBENCH_BIND_ADDR")? {
            config.bind_addr = value.parse().map_err(|source| ConfigError::InvalidBind {
                variable: "WORKBENCH_BIND_ADDR",
                source,
            })?;
        }
        if let Some(value) = environment_path("WORKBENCH_DATABASE_PATH")? {
            config.database_path = value;
        }
        if let Some(value) = environment_string("WORKBENCH_WEB_ORIGIN")? {
            config.web_origin = value;
        }
        config.static_web_dir = environment_path("WORKBENCH_STATIC_WEB_DIR")?;
        config.startup_url_file = environment_path("WORKBENCH_STARTUP_URL_FILE")?;

        Ok(config)
    }
}

fn environment_string(variable: &'static str) -> Result<Option<String>, ConfigError> {
    std::env::var_os(variable)
        .map(|value| {
            value
                .into_string()
                .map_err(|_| ConfigError::InvalidUnicode { variable })
                .and_then(|value| {
                    if value.is_empty() {
                        Err(ConfigError::EmptyValue { variable })
                    } else {
                        Ok(value)
                    }
                })
        })
        .transpose()
}

fn environment_path(variable: &'static str) -> Result<Option<PathBuf>, ConfigError> {
    std::env::var_os(variable)
        .map(|value| {
            if value.is_empty() {
                Err(ConfigError::EmptyValue { variable })
            } else {
                Ok(PathBuf::from(value))
            }
        })
        .transpose()
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{variable} must not be empty")]
    EmptyValue { variable: &'static str },
    #[error("{variable} must contain valid Unicode")]
    InvalidUnicode { variable: &'static str },
    #[error("{variable} is not a valid socket address")]
    InvalidBind {
        variable: &'static str,
        #[source]
        source: std::net::AddrParseError,
    },
}
