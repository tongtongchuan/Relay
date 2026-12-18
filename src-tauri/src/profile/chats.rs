//! Save drafts, one pending submission per chat and interrupted output that
//! Codex may omit. Completed messages are read from Codex on demand.
use super::{Problem, Profile};
use crate::Outcome;
use serde::{Deserialize, Serialize};
use std::{fs, io};
use uuid::Uuid;

const FILE: &str = "chats.json";

#[derive(Default, Deserialize, Serialize)]
pub struct ChatIndex {
    active: Option<u64>,
    chats: Vec<SavedChat>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedChat {
    id: u64,
    workspace_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    draft: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_restored: Option<bool>,
    #[serde(default)]
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery: Option<Recovery>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    fragments: std::collections::BTreeMap<String, Vec<PartialMessage>>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Recovery {
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_id: Option<String>,
    items: Vec<PartialMessage>,
}

#[derive(Deserialize, Serialize)]
struct PartialMessage {
    id: String,
    text: String,
}

impl Profile {
    pub fn chats(self) -> Result<ChatIndex, Problem> {
        let index: ChatIndex = match fs::read(self.root.join(FILE)) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| Problem::Storage),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(ChatIndex::default()),
            Err(err) => Err(err.into()),
        }?;
        self.prune_images(
            index
                .chats
                .iter()
                .flat_map(|chat| {
                    chat.images
                        .iter()
                        .chain(chat.recovery.iter().flat_map(|r| &r.images))
                        .copied()
                })
                .collect(),
        );
        Ok(index)
    }

    pub fn save_chats(self, index: ChatIndex) -> Result<(), Problem> {
        if index.chats.iter().any(|chat| {
            !self
                .catalog
                .workspaces
                .iter()
                .any(|w| w.id == chat.workspace_id)
        }) {
            return Err(Problem::MissingWorkspace);
        }
        self.replace(FILE, &index)
    }
}
