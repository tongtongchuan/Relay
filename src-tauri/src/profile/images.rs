//! Images are identified by content. Neither a WebView path nor a path in
//! conversation history is ever opened. Codex receives only inline images.
use super::{Problem, Profile, private_dir, write_private};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{
    ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Limits, codecs::png::PngEncoder,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, io::Cursor, path::PathBuf, sync::LazyLock};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageLimits {
    max_images: usize,
    #[serde(rename = "maxMiB")]
    max_mib: usize,
    max_side: u32,
}

static LIMITS: LazyLock<ImageLimits> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../src/image-limits.json"))
        .expect("Invalid bundled image limits")
});
const MAX_DECODED_BYTES: usize = 96 * 1024 * 1024;

fn max_bytes() -> usize {
    LIMITS.max_mib * 1024 * 1024
}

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
    limits.max_image_width = Some(LIMITS.max_side);
    limits.max_image_height = Some(LIMITS.max_side);
    limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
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
        if encoded.len() > max_bytes().div_ceil(3) * 4 {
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
        if paths.len() > LIMITS.max_images {
            return Err(Problem::ImageLimit);
        }
        paths
            .iter()
            .map(|path| {
                let meta = fs::symlink_metadata(path).map_err(|_| Problem::MissingImage)?;
                if !meta.is_file() {
                    return Err(Problem::InvalidImage);
                }
                if meta.len() > max_bytes() as u64 {
                    return Err(Problem::ImageLimit);
                }
                let bytes = fs::read(path).map_err(|_| Problem::MissingImage)?;
                self.store_bytes(&bytes)
            })
            .collect()
    }

    pub fn store_rgba(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Uuid, Problem> {
        let sides = 1..=LIMITS.max_side;
        if !sides.contains(&width)
            || !sides.contains(&height)
            || rgba.len() > MAX_DECODED_BYTES
            || rgba.len() != width as usize * height as usize * 4
        {
            return Err(Problem::InvalidImage);
        }
        let mut bytes = vec![];
        PngEncoder::new(&mut bytes)
            .write_image(rgba, width, height, ExtendedColorType::Rgba8)
            .map_err(|_| Problem::InvalidImage)?;
        self.store_bytes(&bytes)
    }

    pub(super) fn store_bytes(&self, data: &[u8]) -> Result<Uuid, Problem> {
        if data.len() > max_bytes() {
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
        if !meta.is_file() || meta.len() > max_bytes() as u64 {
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
        if ids.len() > LIMITS.max_images {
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
