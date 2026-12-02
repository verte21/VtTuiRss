pub mod discovery;
pub mod domain;
pub mod export;
pub mod history;
pub mod reader;
pub mod storage;

use std::path::PathBuf;

pub fn default_data_dir() -> PathBuf {
    if let Some(proj_dirs) = directories::ProjectDirs::from("dev", "vt", "vt-tui-rss") {
        proj_dirs.data_local_dir().to_path_buf()
    } else {
        PathBuf::from(".vt-tui-rss")
    }
}

pub fn default_db_path() -> PathBuf {
    default_data_dir().join("feeds.db")
}
