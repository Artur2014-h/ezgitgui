pub const IPC_PROTOCOL_VERSION: u32 = 4;
pub const APP_NAME: &str = "EasyGit";

/// Backend metadata. Intentionally not serializable: command-specific IPC DTOs
/// are the only types allowed to cross the IPC boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub ipc_protocol_version: u32,
    pub data_dir: String,
    pub schema_version: u32,
}

impl AppInfo {
    pub fn current(data_dir: String, schema_version: u32) -> Self {
        Self {
            name: APP_NAME.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            ipc_protocol_version: IPC_PROTOCOL_VERSION,
            data_dir,
            schema_version,
        }
    }
}
