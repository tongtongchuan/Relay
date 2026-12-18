//! Images are identified by content. Neither a WebView path nor a path in
//! conversation history is ever opened. Codex receives only inline images.
use super::{Problem, Profile, private_dir, write_private};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, io::Cursor, path::PathBuf};
use uuid::Uuid;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMAGES: usize = 4;

fn image_id(data: &[u8]) -> Uuid {
    let digest = Sha256::digest(data);
    Uuid::from_bytes(digest[..16].try_into().unwrap())
}

fn format(data: &[u8]) -> Result<ImageFormat, Problem> {
    match image::guess_format(data) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) => Ok(format),
        _ => Err(Problem::InvalidImage),
    }
}

fn validate(bytes: &[u8]) -> Result<(), Problem> {
    let format = format(bytes)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    reader.decode().map_err(|_| Problem::InvalidImage)?;
    Ok(())
}

impl Profile {
    fn image_dir(&self) -> Result<PathBuf, Problem> {
        let dir = self.root.join("images");
        private_dir(&dir)?;
        Ok(dir)
    }

    pub fn store_image(&self, url: &str) -> Result<Uuid, Problem> {
        let (mime, encoded) = url
            .strip_prefix("data:")
            .and_then(|s| s.split_once(";base64,"))
            .ok_or(Problem::InvalidImage)?;
        if encoded.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err(Problem::ImageLimit);
        }
        let data = BASE64_STANDARD
            .decode(encoded)
            .map_err(|_| Problem::InvalidImage)?;
        if format(&data)?.to_mime_type() != mime {
            return Err(Problem::InvalidImage);
        }
        self.store_bytes(&data)
    }

    pub fn import_drop(&self, paths: &[PathBuf]) -> Result<Vec<Uuid>, Problem> {
        if paths.len() > MAX_IMAGES {
            return Err(Problem::ImageLimit);
        }
        paths
            .iter()
            .map(|path| {
                let meta = fs::symlink_metadata(path).map_err(|_| Problem::MissingImage)?;
                if !meta.is_file() {
                    return Err(Problem::InvalidImage);
                }
                if meta.len() > MAX_BYTES as u64 {
                    return Err(Problem::ImageLimit);
                }
                let bytes = fs::read(path).map_err(|_| Problem::MissingImage)?;
                self.store_bytes(&bytes)
            })
            .collect()
    }

    pub fn store_bytes(&self, data: &[u8]) -> Result<Uuid, Problem> {
        if data.len() > MAX_BYTES {
            return Err(Problem::ImageLimit);
        }
        validate(data)?;
        let id = image_id(data);
        let path = self.image_dir()?.join(id.to_string());
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.is_file() {
                return Err(Problem::InvalidImage);
            }
            if meta.len() == data.len() as u64 && fs::read(&path)? == data {
                return Ok(id);
            }
            fs::remove_file(&path)?;
        }
        write_private(&path, data)?;
        Ok(id)
    }

    pub fn image(&self, id: Uuid) -> Result<String, Problem> {
        let path = self.image_dir()?.join(id.to_string());
        let meta = fs::symlink_metadata(&path).map_err(|_| Problem::MissingImage)?;
        if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
            return Err(Problem::InvalidImage);
        }
        let data = fs::read(&path).map_err(|_| Problem::MissingImage)?;
        if image_id(&data) != id {
            return Err(Problem::InvalidImage);
        }
        let mime = format(&data)?.to_mime_type();
        Ok(format!(
            "data:{mime};base64,{}",
            BASE64_STANDARD.encode(data)
        ))
    }

    pub(crate) fn attachments(&self, ids: &[Uuid]) -> Result<Vec<String>, Problem> {
        if ids.len() > MAX_IMAGES {
            return Err(Problem::ImageLimit);
        }
        ids.iter().map(|id| self.image(*id)).collect()
    }

    // On startup the index is the only owner of unsent images. Completed
    // turns can repopulate this cache from Codex without contacting a provider.
    pub(super) fn prune_images(&self, keep: HashSet<Uuid>) {
        let Ok(dir) = self.image_dir() else { return };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if let Ok(id) = Uuid::parse_str(&entry.file_name().to_string_lossy())
                && !keep.contains(&id)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}
