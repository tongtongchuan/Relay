//! Bind every turn to a verified local folder and provider. A model change
//! takes effect in turn/start even when a live resume keeps the old model.
use super::Failure;
use crate::profile::{Target, token_args};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) struct Route {
    cwd: PathBuf,
    provider: String,
    pub(super) model: String,
    live_model: Option<String>,
}

impl Route {
    pub(super) fn prepare(target: Target, executable: &Path) -> (Self, Value) {
        let route = Self {
            cwd: target.cwd,
            provider: target.provider.codex_id(),
            model: target.model,
            live_model: None,
        };
        // A 1 ms cache lets the next turn pick up a rotated key. Codex may spawn Relay once per request.
        let provider_config = json!({
            "name": target.provider.name, "base_url": target.provider.base_url,
            "wire_api": "responses",
            "auth": {
                "command": executable, "cwd": target.auth_dir,
                "args": token_args(target.provider.id),
                "refresh_interval_ms": 1
            }
        });
        let config = json!({
            "cwd": route.cwd, "modelProvider": route.provider, "model": route.model,
            "config": { "model_providers": { (route.provider.clone()): provider_config } }
        });
        (route, config)
    }

    pub(super) fn inspect(&mut self, saved: &Value, previous: &str) -> Result<(), Failure> {
        if !self.matches_thread(saved, Some(previous)) {
            return Err(Failure::WrongTarget);
        }
        match saved["status"]["type"].as_str() {
            Some("active") => return Err(Failure::Busy),
            Some("idle") => self.live_model = saved["model"].as_str().map(str::to_owned),
            Some("notLoaded") => (),
            _ => return Err(Failure::ThreadUnavailable),
        }
        Ok(())
    }

    fn matches_folder(&self, value: &Value) -> bool {
        value
            .as_str()
            .and_then(|s| dunce::canonicalize(s).ok())
            .as_ref()
            == Some(&self.cwd)
    }

    fn matches_thread(&self, thread: &Value, previous: Option<&str>) -> bool {
        thread["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && previous.is_none_or(|old| old == id))
            && self.matches_folder(&thread["cwd"])
            && thread["modelProvider"] == self.provider
    }

    // An already loaded thread can ignore resume overrides. Only its verified
    // current model or the requested model is valid before the turn override.
    pub(super) fn validate(
        &self,
        result: &Value,
        previous: Option<&str>,
    ) -> Result<String, Failure> {
        let thread = &result["thread"];
        if !self.matches_thread(thread, previous)
            || !self.matches_folder(&result["cwd"])
            || result["modelProvider"] != self.provider
            || thread["model"] != result["model"]
            || (result["model"] != self.model
                && !self
                    .live_model
                    .as_ref()
                    .is_some_and(|model| result["model"] == *model))
        {
            return Err(Failure::WrongTarget);
        }
        Ok(thread["id"].as_str().unwrap().to_owned())
    }
}
