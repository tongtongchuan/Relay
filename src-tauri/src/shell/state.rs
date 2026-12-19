use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

use parking_lot::RwLock;

use crate::core::RelayCore;

use super::i18n::{ShellLanguage, system_language};

#[derive(Clone)]
pub struct AppState {
    pub core: Arc<RelayCore>,
    pub active_thread: Arc<RwLock<Option<String>>>,
    pub pending_counts: Arc<RwLock<HashMap<String, usize>>>,
    pub language: Arc<RwLock<ShellLanguage>>,
    pub quitting: Arc<AtomicBool>,
    pub app_data_dir: PathBuf,
}

impl AppState {
    pub fn new(core: Arc<RelayCore>, app_data_dir: PathBuf) -> Self {
        Self {
            core,
            active_thread: Arc::new(RwLock::new(None)),
            pending_counts: Arc::new(RwLock::new(HashMap::new())),
            language: Arc::new(RwLock::new(system_language())),
            quitting: Arc::new(AtomicBool::new(false)),
            app_data_dir,
        }
    }
}
