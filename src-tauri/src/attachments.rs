//! The OS supplies drop paths. The window can consume the current drop once
//! but cannot ask the desktop to read an arbitrary local path.
use crate::profile_for;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use relay::profile::Problem;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, Window, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use uuid::Uuid;

#[derive(Default)]
pub struct DropSlot(Mutex<Option<(Uuid, Vec<PathBuf>)>>);

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::DragDrop(event) = event else {
        return;
    };
    let payload = match event {
        DragDropEvent::Enter { .. } => "enter".to_string(),
        DragDropEvent::Leave => "leave".to_string(),
        DragDropEvent::Drop { paths, .. } => {
            let token = Uuid::new_v4();
            let slot = window.state::<DropSlot>();
            *slot.0.lock().unwrap() = Some((token, paths.clone()));
            token.to_string()
        }
        _ => return,
    };
    let _ = window.emit("relay-image-drop", payload);
}

#[tauri::command]
pub async fn dropped_images(app: AppHandle, token: Uuid) -> Result<Vec<Uuid>, Problem> {
    let (_, paths) = app
        .state::<DropSlot>()
        .0
        .lock()
        .unwrap()
        .take_if(|(id, _)| *id == token)
        .ok_or(Problem::MissingImage)?;
    tauri::async_runtime::spawn_blocking(move || profile_for(&app)?.import_drop(&paths))
        .await
        .map_err(|_| Problem::Storage)?
}

#[tauri::command]
pub async fn paste_image(app: AppHandle) -> Result<Vec<Uuid>, Problem> {
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(image) = app.clipboard().read_image() else {
            return Ok(vec![]);
        };
        if image.width() > 8192 || image.height() > 8192 || image.rgba().len() > 96 * 1024 * 1024 {
            return Err(Problem::InvalidImage);
        }
        let mut bytes = vec![];
        PngEncoder::new(&mut bytes)
            .write_image(
                image.rgba(),
                image.width(),
                image.height(),
                ExtendedColorType::Rgba8,
            )
            .map_err(|_| Problem::InvalidImage)?;
        Ok(vec![profile_for(&app)?.store_bytes(&bytes)?])
    })
    .await
    .map_err(|_| Problem::Storage)?
}

#[tauri::command]
pub async fn copy_text(app: AppHandle, text: String) -> Result<(), ()> {
    tauri::async_runtime::spawn_blocking(move || app.clipboard().write_text(text).map_err(|_| ()))
        .await
        .map_err(|_| ())?
}
