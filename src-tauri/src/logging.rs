use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;

const DEFAULT_MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
static LOG_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// A bounded file appender that rotates the active file to `<name>.1` before it
/// exceeds its configured size. Writes are serialized so concurrent log producers
/// cannot interleave rotation and append operations.
#[derive(Debug)]
pub struct RollingFileLog {
    path: PathBuf,
    max_bytes: u64,
}

impl RollingFileLog {
    pub fn new(path: PathBuf) -> Self {
        Self::with_max_bytes(path, DEFAULT_MAX_LOG_BYTES)
    }

    pub fn with_max_bytes(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path,
            max_bytes: max_bytes.max(1),
        }
    }

    pub fn append(&self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let _guard = LOG_WRITE_LOCK.lock();
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let payload = bounded_tail(chunk, self.max_bytes as usize);
        if payload.is_empty() {
            return;
        }
        let current_size = fs::metadata(&self.path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if current_size > 0 && current_size.saturating_add(payload.len() as u64) > self.max_bytes {
            let backup = self.backup_path();
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&self.path, &backup);
        }
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = file.write_all(payload.as_bytes());
        }
    }

    fn backup_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_os_string();
        name.push(".1");
        PathBuf::from(name)
    }
}

fn bounded_tail(chunk: &str, max_bytes: usize) -> &str {
    if chunk.len() <= max_bytes {
        return chunk;
    }
    let mut start = chunk.len().saturating_sub(max_bytes);
    while start < chunk.len() && !chunk.is_char_boundary(start) {
        start += 1;
    }
    &chunk[start..]
}

struct FileLogger {
    file: RollingFileLog,
    level: LevelFilter,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let line = format!(
            "[{timestamp}] {} {}: {}\n",
            record.level(),
            record.target(),
            record.args()
        );
        self.file.append(&line);
    }

    fn flush(&self) {}
}

/// Installs the process-wide file logger. Relay logs live under the application
/// data directory and are bounded so they cannot grow without limit.
pub fn init(path: PathBuf) {
    let level = configured_level();
    let logger = FileLogger {
        file: RollingFileLog::new(path),
        level,
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

fn configured_level() -> LevelFilter {
    let Some(raw) = std::env::var_os("RUST_LOG") else {
        return LevelFilter::Info;
    };
    let raw = raw.to_string_lossy();
    raw.split(',')
        .filter_map(|directive| directive.rsplit('=').next())
        .find_map(parse_level)
        .unwrap_or(LevelFilter::Info)
}

fn parse_level(value: &str) -> Option<LevelFilter> {
    match value.trim().to_ascii_lowercase().as_str() {
        "off" => Some(LevelFilter::Off),
        "error" => Some(LevelFilter::Error),
        "warn" => Some(LevelFilter::Warn),
        "info" => Some(LevelFilter::Info),
        "debug" => Some(LevelFilter::Debug),
        "trace" => Some(LevelFilter::Trace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_before_exceeding_limit() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("relay.log");
        let log = RollingFileLog::with_max_bytes(path.clone(), 10);

        log.append("12345678");
        log.append("abcd");

        assert_eq!(fs::read_to_string(&path).unwrap(), "abcd");
        assert_eq!(
            fs::read_to_string(dir.path().join("relay.log.1")).unwrap(),
            "12345678"
        );
        assert!(fs::metadata(&path).unwrap().len() <= 10);
    }

    #[test]
    fn bounds_an_oversized_single_write() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("codex.log");
        let log = RollingFileLog::with_max_bytes(path.clone(), 6);

        log.append("abcdefghij");

        assert_eq!(fs::read_to_string(&path).unwrap(), "efghij");
    }

    #[test]
    fn parses_simple_log_levels() {
        assert_eq!(parse_level("DEBUG"), Some(LevelFilter::Debug));
        assert_eq!(parse_level("nonsense"), None);
    }
}
