use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tokio::io::AsyncReadExt;

use super::{LocalFile, canonical, local_path, resolve_for, unavailable, unsafe_path};
use crate::core::attachments::{MAX_ATTACHMENT_BYTES, check_size, image_mime};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{Attachment, ConversationTarget};
use crate::shell::{commands::store_attachment_bytes, state::AppState};

#[derive(Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AttachmentSource {
    Images,
    Files,
    Folders,
    Drop { paths: Vec<String> },
}

#[derive(Default, Serialize, Type)]
pub struct AttachmentBatch {
    attachments: Vec<Attachment>,
    error: Option<CoreError>,
}

async fn pick(app: AppHandle, source: AttachmentSource) -> CoreResult<Vec<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let picker = app.dialog().file();
    let send = move |paths| {
        let _ = tx.send(paths);
    };
    match source {
        AttachmentSource::Drop { paths } => {
            return Ok(paths.into_iter().map(PathBuf::from).collect());
        }
        AttachmentSource::Folders => picker.pick_folders(send),
        AttachmentSource::Files => picker.pick_files(send),
        AttachmentSource::Images => picker
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .pick_files(send),
    }
    rx.await
        .map_err(|_| unavailable())?
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.into_path().map_err(|_| unavailable()))
        .collect()
}

#[tauri::command]
pub async fn attachment_add(
    app: AppHandle,
    state: State<'_, AppState>,
    source: AttachmentSource,
    allow_images: bool,
) -> CoreResult<AttachmentBatch> {
    let paths = pick(app, source).await?;
    Ok(import(&state.app_data_dir, paths, allow_images).await)
}

async fn import(data: &Path, paths: Vec<PathBuf>, allow_images: bool) -> AttachmentBatch {
    let mut batch = AttachmentBatch::default();
    // Copy at most one image at a time. Preserve successful selections even
    // when another entry was deleted, too large, or the model is text-only.
    for path in paths {
        match add(data, &path, allow_images).await {
            Ok(attachment) => batch.attachments.push(attachment),
            Err(error) if batch.error.is_none() => batch.error = Some(error),
            Err(_) => {}
        }
    }
    batch
}

async fn add(data: &Path, path: &Path, allow_images: bool) -> CoreResult<Attachment> {
    if !path.is_absolute() {
        return Err(unsafe_path());
    }
    let raw = path.to_str().ok_or_else(unavailable)?;
    local_path(raw)?;
    let metadata = tokio::fs::metadata(path).await.map_err(|_| unavailable())?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(raw);
    if metadata.is_file() && image_mime(path).is_some() {
        if !allow_images {
            return Err(CoreError::new(
                codes::IMAGES_UNSUPPORTED,
                "The model cannot read images",
            ));
        }
        let (bytes, _) = read_image(path).await?;
        return store_attachment_bytes(data, name, bytes).await;
    }
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(unavailable());
    }
    Ok(Attachment {
        id: uuid::Uuid::new_v4().to_string(),
        path: raw.into(),
        name: Some(name.into()),
        mime_type: metadata.is_dir().then(|| "inode/directory".into()),
    })
}

async fn read_image(path: &Path) -> CoreResult<(Vec<u8>, &'static str)> {
    if image_mime(path).is_none() {
        return Err(CoreError::new(
            codes::ATTACHMENT_INVALID,
            "Unsupported image",
        ));
    }
    let metadata = tokio::fs::metadata(path).await.map_err(|_| unavailable())?;
    if !metadata.is_file() {
        return Err(unavailable());
    }
    check_size(metadata.len())?;
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(MAX_ATTACHMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    check_size(bytes.len() as u64)?;
    // Do not return arbitrary files to the renderer. In particular, an
    // extension alone must never turn HTML, SVG or text into an image.
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if bytes.starts_with(b"BM") && bytes.get(6..10) == Some(&[0; 4]) {
        "image/bmp"
    } else {
        return Err(CoreError::new(codes::ATTACHMENT_INVALID, "Invalid image"));
    };
    Ok((bytes, mime))
}

#[derive(Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ImagePreview {
    Ready { src: String },
    Outside { path: String },
}

fn within(path: &Path, root: &Path, folder: &str) -> bool {
    // Never trust a symlink replacing the attachment or generation directory.
    canonical(root).is_ok_and(|root| path.starts_with(Path::new(&root).join(folder)))
}

#[tauri::command]
pub async fn image_preview(
    state: State<'_, AppState>,
    target: ConversationTarget,
    path: String,
    confirmed_path: Option<String>,
) -> CoreResult<ImagePreview> {
    let file = resolve_for(&state, &target, &path)?;
    let home = if file.outside && !within(Path::new(&file.path), &state.app_data_dir, "attachments")
    {
        state.core.get_settings().await?.active_codex_home
    } else {
        None
    };
    preview(
        file,
        &state.app_data_dir,
        home.as_ref().map(|h| Path::new(&h.path)),
        confirmed_path.as_deref(),
    )
    .await
}

async fn preview(
    file: LocalFile,
    data: &Path,
    home: Option<&Path>,
    confirmed: Option<&str>,
) -> CoreResult<ImagePreview> {
    let resolved = Path::new(&file.path);
    if file.outside
        && !within(resolved, data, "attachments")
        && !home.is_some_and(|root| within(resolved, root, "generated_images"))
        && confirmed != Some(&file.path)
    {
        return Ok(ImagePreview::Outside { path: file.path });
    }
    if canonical(resolved)? != file.path {
        return Err(unavailable());
    }
    let (bytes, mime) = read_image(resolved).await?;
    Ok(ImagePreview::Ready {
        src: format!("data:{mime};base64,{}", STANDARD.encode(bytes)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::{
        mapping::map_item,
        presets::build_user_input,
        protocol::{ThreadItem, UserInput},
    };
    use crate::core::model::TimelineItemKind;
    use std::fs;

    #[tokio::test]
    async fn mixed_import_keeps_directory_and_documents_as_paths_and_copies_images_in_order() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("cache");
        let folder = root.path().join("samples.png");
        let document = root.path().join("report.txt");
        let image = root.path().join("plot.PNG");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("do-not-copy.txt"), "private").unwrap();
        fs::File::create(&document)
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES as u64 + 1)
            .unwrap();
        fs::write(&image, b"\x89PNG\r\n\x1a\n").unwrap();
        let batch = import(
            &cache,
            vec![folder.clone(), image.clone(), document.clone()],
            true,
        )
        .await;
        assert!(batch.error.is_none());
        assert_eq!(batch.attachments.len(), 3);
        assert_eq!(batch.attachments[0].path, folder.to_str().unwrap());
        assert_eq!(batch.attachments[2].path, document.to_str().unwrap());
        let cached = &batch.attachments[1].path;
        let resolved = canonical(Path::new(cached)).unwrap();
        assert!(within(Path::new(&resolved), &cache, "attachments"));
        assert_eq!(fs::read(cached).unwrap(), fs::read(&image).unwrap());
        assert_eq!(fs::read_dir(cache.join("attachments")).unwrap().count(), 1);
        let content = build_user_input("", &batch.attachments);
        assert!(
            matches!(content.as_slice(), [UserInput::Text { text, .. }, UserInput::LocalImage { path, .. }]
            if text.contains(folder.to_str().unwrap()) && text.contains(document.to_str().unwrap()) && path == cached)
        );
        let item = ThreadItem::UserMessage {
            id: "x".into(),
            content: Some(content),
            client_id: None,
        };
        let TimelineItemKind::UserMessage {
            attachments, text, ..
        } = map_item("turn", &item, 0).kind
        else {
            panic!()
        };
        assert!(text.is_empty());
        assert_eq!(build_user_input("", &attachments).len(), 2);
        let restricted = import(&cache, vec![image, folder, document], false).await;
        assert_eq!(restricted.attachments.len(), 2);
        assert_eq!(restricted.error.unwrap().code, codes::IMAGES_UNSUPPORTED);
    }

    #[tokio::test]
    async fn only_cached_and_generated_images_can_preview_automatically_outside_the_workspace() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let home = root.path().join("home");
        let generated = home.join("generated_images").join("chart.png");
        let cached = data.join("attachments").join("draft.png");
        let outside = root.path().join("other.png");
        for path in [&generated, &cached, &outside] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"\x89PNG\r\n\x1a\n").unwrap();
        }
        let resolve = |path: &Path| super::super::resolve(None, path.to_str().unwrap()).unwrap();
        for path in [&generated, &cached] {
            let result = preview(resolve(path), &data, Some(&home), None)
                .await
                .unwrap();
            assert!(
                matches!(result, ImagePreview::Ready { src } if src.starts_with("data:image/png;base64,"))
            );
        }
        let path = canonical(&outside).unwrap();
        let blocked = preview(resolve(&outside), &data, Some(&home), Some("other.png"))
            .await
            .unwrap();
        assert!(matches!(blocked, ImagePreview::Outside { path: ref actual } if actual == &path));
        let result = preview(resolve(&outside), &data, Some(&home), Some(&path))
            .await
            .unwrap();
        assert!(matches!(result, ImagePreview::Ready { .. }));
        #[cfg(unix)]
        {
            let link = home.join("generated_images").join("link.png");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let result = preview(resolve(&link), &data, Some(&home), None)
                .await
                .unwrap();
            assert!(matches!(result, ImagePreview::Outside { path: actual } if actual == path));
        }
    }

    #[tokio::test]
    async fn previews_reject_fake_images_directories_and_oversized_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fake.png");
        fs::write(&path, "<svg>not an image</svg>").unwrap();
        assert_eq!(
            read_image(&path).await.unwrap_err().code,
            codes::ATTACHMENT_INVALID
        );
        assert!(read_image(root.path()).await.is_err());
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES as u64 + 1)
            .unwrap();
        assert_eq!(
            read_image(&path).await.unwrap_err().code,
            codes::ATTACHMENT_TOO_LARGE
        );
    }
}
