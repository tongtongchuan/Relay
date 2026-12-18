//! Bind every turn to a verified local folder and provider. A model change
//! takes effect in turn/start even when a live resume keeps the old model.
use super::Failure;
use crate::profile::{Target, token_args};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) struct Route {
    cwd: PathBuf,
    provider: String,
    model: String,
    pending: Pending,
}

enum Pending {
    Start,
    Read {
        thread: String,
        config: Value,
    },
    Resume {
        thread: String,
        live_model: Option<String>,
    },
}

pub(super) enum Next {
    Resume { route: Route, params: Value },
    Ready { thread: String, model: String },
}

impl Route {
    pub(super) fn prepare(
        target: Target,
        executable: &Path,
        previous: Option<String>,
        id: u64,
    ) -> (Self, Value) {
        let provider = target.provider.codex_id();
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
            "cwd": target.cwd, "modelProvider": provider, "model": target.model,
            "config": { "model_providers": { (provider.clone()): provider_config } }
        });
        let (pending, frame) = if let Some(thread) = previous {
            let read = json!({"id":id,"method":"thread/read","params":{"threadId":thread}});
            (Pending::Read { thread, config }, read)
        } else {
            (
                Pending::Start,
                json!({"id":id,"method":"thread/start","params":config}),
            )
        };
        (
            Self {
                cwd: target.cwd,
                provider,
                model: target.model,
                pending,
            },
            frame,
        )
    }

    pub(super) fn previous(&self) -> Option<&str> {
        match &self.pending {
            Pending::Start => None,
            Pending::Read { thread, .. } | Pending::Resume { thread, .. } => Some(thread),
        }
    }

    // Consume each request once. Only a verified read can produce a resume request.
    pub(super) fn receive(self, response: &Value) -> Result<Next, Failure> {
        if response.get("error").is_some() {
            return Err(match self.pending {
                Pending::Read { .. } => Failure::ThreadUnavailable,
                _ => Failure::RequestFailed,
            });
        }
        let result = &response["result"];
        let saved = &result["thread"];
        let id = saved["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(Failure::WrongTarget)?;
        if self.previous().is_some_and(|previous| previous != id)
            || !self.matches_folder(&saved["cwd"])
            || saved["modelProvider"] != self.provider
        {
            return Err(Failure::WrongTarget);
        }
        let live_model = match self.pending {
            Pending::Read { thread, mut config } => {
                let live_model = match saved["status"]["type"].as_str() {
                    Some("active") => return Err(Failure::Busy),
                    Some("idle") => saved["model"].as_str().map(str::to_owned),
                    Some("notLoaded") => None,
                    _ => return Err(Failure::ThreadUnavailable),
                };
                config["threadId"] = json!(thread);
                config["excludeTurns"] = json!(true);
                let route = Self {
                    pending: Pending::Resume { thread, live_model },
                    ..self
                };
                return Ok(Next::Resume {
                    route,
                    params: config,
                });
            }
            Pending::Start => None,
            Pending::Resume { ref live_model, .. } => live_model.as_deref(),
        };

        // A live thread may keep its verified model until the next turn.
        if !self.matches_folder(&result["cwd"])
            || result["modelProvider"] != self.provider
            || saved["model"] != result["model"]
            || (result["model"] != self.model
                && !live_model.is_some_and(|model| result["model"] == model))
        {
            return Err(Failure::WrongTarget);
        }
        Ok(Next::Ready {
            thread: id.to_owned(),
            model: self.model,
        })
    }

    fn matches_folder(&self, value: &Value) -> bool {
        value
            .as_str()
            .and_then(|s| dunce::canonicalize(s).ok())
            .as_ref()
            == Some(&self.cwd)
    }
}
