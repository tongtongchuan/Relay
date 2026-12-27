mod file;
mod markdown;
mod references;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use super::i18n::ShellLanguage;
use super::state::AppState;
use crate::core::errors::{CoreError, CoreResult, codes};

#[derive(Debug, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub timestamps: bool,
    pub reasoning: bool,
    pub tools: bool,
    pub file_changes: bool,
}

/// The webview supplies neither a file path nor arbitrary bytes. Only the
/// native picker grants a destination. False means the user cancelled.
#[tauri::command]
pub async fn thread_export(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    options: ExportOptions,
) -> CoreResult<bool> {
    let history = state.core.read_history(&thread_id).await?;
    let language = *state.language.read();
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let title = markdown::title(&history, language);
        let picked = app
            .dialog()
            .file()
            .add_filter("Markdown", &["md"])
            .set_file_name(file::suggested_name(&title))
            .blocking_save_file()
            .map(|f| {
                f.into_path()
                    .map_err(|_| CoreError::new(codes::IO_ERROR, "Expected a local file"))
            })
            .transpose()?;
        let saved = file::save(
            picked,
            |path| {
                let name = path.display();
                let message = match language {
                    ShellLanguage::En => format!("Replace the existing file “{name}”?"),
                    ShellLanguage::ZhCn => format!("是否覆盖已有文件“{name}”？"),
                };
                app.dialog()
                    .message(message)
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancel)
                    .blocking_show()
            },
            |out| {
                use std::io::Write;
                out.write_all(
                    markdown::render(&history, &options, language, |id, text| {
                        // Source titles are local metadata. If absent, the excerpt
                        // in the target still stands alone. Never read the source.
                        core.reference_links(&thread_id, id, text)
                            .unwrap_or_default()
                    })
                    .as_bytes(),
                )
            },
        )?;
        Ok(saved)
    })
    .await
    .map_err(|err| CoreError::internal(err.to_string()))?
}

#[cfg(test)]
mod tests;
