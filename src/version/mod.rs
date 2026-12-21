pub mod registry;

use crate::system::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Version information structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionInfo {
    pub version: String,
    pub install_path: PathBuf,
    pub is_active: bool,
    pub install_date: Timestamp,
    pub size_bytes: u64,
}
