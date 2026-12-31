use super::errors::{CoreError, CoreResult, codes};

pub(crate) const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

pub(crate) fn check_size(bytes: u64) -> CoreResult<()> {
    if bytes > MAX_ATTACHMENT_BYTES as u64 {
        return Err(CoreError::new(
            codes::ATTACHMENT_TOO_LARGE,
            "Attachment is too large",
        ));
    }
    Ok(())
}

pub(crate) fn image_mime(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}
