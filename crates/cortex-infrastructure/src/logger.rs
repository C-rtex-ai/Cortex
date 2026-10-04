use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{ClockPort, LogLevel, LogPort, LogRecord, LogValue};
use cortex_domain::time::Timestamp;
use serde_json::{Map, Value};

use crate::config::LoggingConfig;
use crate::filesystem::replace_with_retry;

const ACTIVE_FILE_NAME: &str = "cortex.log";
const MODULE: &str = "infrastructure.logger";
const REDACTED: &str = "[REDACTED]";

/// Central structured logger: one JSON object per line in `logs/cortex.log`
/// with `ts`, `level`, `module`, `event`, `correlation_id` and `fields`.
/// Secrets arrive already redacted (`LogValue::Redacted`). The log is bounded:
/// it rotates at `max_file_bytes` and keeps at most `max_files` files.
pub struct FileLogger {
    min_level: LogLevel,
    clock: Arc<dyn ClockPort>,
    sink: Mutex<LogFiles>,
}

impl FileLogger {
    pub fn open(
        logs_dir: &Path,
        settings: &LoggingConfig,
        clock: Arc<dyn ClockPort>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let active_path = logs_dir.join(ACTIVE_FILE_NAME);
        let (file, size) = open_for_append(&active_path).map_err(|error| {
            CortexError::new(
                "logger.open_failed",
                ErrorCategory::Integration,
                format!("Could not open the log file {}", active_path.display()),
                correlation_id,
            )
            .with_remediation("Check that the logs directory is writable.")
            .with_cause(error)
        })?;
        Ok(Self {
            min_level: settings.level,
            clock,
            sink: Mutex::new(LogFiles {
                dir: logs_dir.to_path_buf(),
                file,
                size,
                max_file_bytes: settings.max_file_bytes,
                max_files: settings.max_files,
                write_failure_reported: false,
            }),
        })
    }
}

impl LogPort for FileLogger {
    fn log(&self, record: LogRecord) {
        if record.level > self.min_level {
            return;
        }
        let now = self.clock.now();
        let line = render(&record, now);
        let mut sink = self.sink.lock().unwrap_or_else(PoisonError::into_inner);
        if sink.size > 0
            && sink.size + line.len() as u64 > sink.max_file_bytes
            && let Err(error) = sink.rotate()
        {
            sink.truncate_after_failed_rotation(&error, &record.correlation_id, now);
        }
        sink.append(&line);
    }
}

struct LogFiles {
    dir: PathBuf,
    file: File,
    size: u64,
    max_file_bytes: u64,
    max_files: u32,
    write_failure_reported: bool,
}

impl LogFiles {
    /// `cortex.log` becomes `cortex.1.log`, `cortex.1.log` becomes
    /// `cortex.2.log`, ...; the oldest file beyond `max_files` is replaced.
    fn rotate(&mut self) -> io::Result<()> {
        if self.max_files <= 1 {
            return self.truncate();
        }
        for index in (1..self.max_files - 1).rev() {
            match replace_with_retry(&self.rotated_path(index), &self.rotated_path(index + 1)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        let active_path = self.dir.join(ACTIVE_FILE_NAME);
        replace_with_retry(&active_path, &self.rotated_path(1))?;
        (self.file, self.size) = open_for_append(&active_path)?;
        Ok(())
    }

    fn truncate(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.size = 0;
        Ok(())
    }

    /// Keeps the log bounded when rotation is impossible (e.g. another program
    /// holds a log file open without sharing): the active file is emptied and
    /// the reason is the first record written to it.
    fn truncate_after_failed_rotation(
        &mut self,
        error: &io::Error,
        correlation_id: &CorrelationId,
        now: Timestamp,
    ) {
        if let Err(truncate_error) = self.truncate() {
            self.report_write_failure(&truncate_error);
        }
        let notice = LogRecord::new(
            LogLevel::Warn,
            MODULE,
            "logger.rotation_failed",
            correlation_id,
        )
        .field("error", error.to_string());
        self.append(&render(&notice, now));
    }

    fn append(&mut self, line: &str) {
        match self.file.write_all(line.as_bytes()) {
            Ok(()) => self.size += line.len() as u64,
            Err(error) => self.report_write_failure(&error),
        }
    }

    /// Last resort when the log itself cannot be written: tell stderr once.
    fn report_write_failure(&mut self, error: &io::Error) {
        if !self.write_failure_reported {
            self.write_failure_reported = true;
            eprintln!(
                "cortex: cannot write the log in {}: {error}",
                self.dir.display()
            );
        }
    }

    fn rotated_path(&self, index: u32) -> PathBuf {
        self.dir.join(format!("cortex.{index}.log"))
    }
}

/// Opens the log for writing at its end. Not `append(true)`: on Windows an
/// append-only handle lacks `FILE_WRITE_DATA`, so it could not be truncated.
/// Positioning is safe because the instance lock makes this process the only
/// writer of the data directory.
fn open_for_append(path: &Path) -> io::Result<(File, u64)> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    let size = file.seek(SeekFrom::End(0))?;
    Ok((file, size))
}

fn render(record: &LogRecord, at: Timestamp) -> String {
    let fields: Map<String, Value> = record
        .fields
        .iter()
        .map(|(name, value)| {
            let value = match value {
                LogValue::Text(text) => Value::from(text.as_str()),
                LogValue::Integer(number) => Value::from(*number),
                LogValue::Redacted => Value::from(REDACTED),
            };
            ((*name).to_owned(), value)
        })
        .collect();
    format!(
        "{{\"ts\":{},\"level\":{},\"module\":{},\"event\":{},\"correlation_id\":{},\"fields\":{}}}\n",
        Value::from(at.to_rfc3339()),
        Value::from(record.level.as_str()),
        Value::from(record.module),
        Value::from(record.event),
        Value::from(record.correlation_id.as_str()),
        Value::Object(fields),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use cortex_domain::ports::IdPort;
    use cortex_domain::secret::Secret;
    use serde_json::json;

    use super::*;

    struct FixedClock;

    impl ClockPort for FixedClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_791_070_931_047)
        }
    }

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-log".to_owned()
        }
    }

    fn logger(dir: &Path, settings: LoggingConfig) -> FileLogger {
        FileLogger::open(
            dir,
            &settings,
            Arc::new(FixedClock),
            &CorrelationId::generate(&FixedId),
        )
        .unwrap()
    }

    fn record(level: LogLevel, event: &'static str) -> LogRecord {
        LogRecord::new(
            level,
            "test.module",
            event,
            &CorrelationId::generate(&FixedId),
        )
    }

    fn lines(path: &Path) -> Vec<Value> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn writes_one_structured_json_line_per_record() {
        let dir = tempfile::tempdir().unwrap();
        let logger = logger(dir.path(), LoggingConfig::default());

        logger.log(
            record(LogLevel::Info, "core.ready")
                .field("to", "READY")
                .field("pid", 42_u32),
        );

        assert_eq!(
            lines(&dir.path().join(ACTIVE_FILE_NAME)),
            [json!({
                "ts": "2026-10-03T23:42:11.047Z",
                "level": "info",
                "module": "test.module",
                "event": "core.ready",
                "correlation_id": "corr-log",
                "fields": {"to": "READY", "pid": 42}
            })]
        );
    }

    #[test]
    fn a_value_marked_as_secret_never_reaches_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let logger = logger(dir.path(), LoggingConfig::default());
        let token = Secret::new("sk-live-0123456789");

        logger.log(record(LogLevel::Error, "runtime.auth_failed").field("token", &token));

        let contents = fs::read_to_string(dir.path().join(ACTIVE_FILE_NAME)).unwrap();
        assert!(!contents.contains("sk-live-0123456789"));
        assert_eq!(
            lines(&dir.path().join(ACTIVE_FILE_NAME))[0]["fields"]["token"],
            REDACTED
        );
    }

    #[test]
    fn records_below_the_configured_level_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let settings = LoggingConfig {
            level: LogLevel::Warn,
            ..LoggingConfig::default()
        };
        let logger = logger(dir.path(), settings);

        logger.log(record(LogLevel::Info, "discarded"));
        logger.log(record(LogLevel::Error, "kept"));

        let events: Vec<_> = lines(&dir.path().join(ACTIVE_FILE_NAME))
            .iter()
            .map(|line| line["event"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(events, ["kept"]);
    }

    #[test]
    fn rotation_keeps_the_log_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let settings = LoggingConfig {
            max_file_bytes: 400,
            max_files: 3,
            ..LoggingConfig::default()
        };
        let logger = logger(dir.path(), settings);

        for _ in 0..40 {
            logger.log(record(LogLevel::Info, "core.tick").field("padding", "x".repeat(60)));
        }

        let mut files: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, ["cortex.1.log", "cortex.2.log", "cortex.log"]);
        for file in &files {
            let size = fs::metadata(dir.path().join(file)).unwrap().len();
            assert!(size <= 400, "{file} has {size} bytes");
        }
    }

    #[test]
    fn a_single_log_file_is_truncated_instead_of_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let settings = LoggingConfig {
            max_file_bytes: 400,
            max_files: 1,
            ..LoggingConfig::default()
        };
        let logger = logger(dir.path(), settings);

        for index in 0..40_u32 {
            logger.log(record(LogLevel::Info, "core.tick").field("index", index));
        }

        let active = dir.path().join(ACTIVE_FILE_NAME);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(fs::metadata(&active).unwrap().len() <= 400);
        let last = lines(&active).pop().unwrap();
        assert_eq!(last["fields"]["index"], 39);
    }

    #[cfg(windows)]
    #[test]
    fn failed_rotation_still_keeps_the_log_bounded() {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        let dir = tempfile::tempdir().unwrap();
        let settings = LoggingConfig {
            max_file_bytes: 1000,
            max_files: 3,
            ..LoggingConfig::default()
        };
        let logger = logger(dir.path(), settings);
        let active = dir.path().join(ACTIVE_FILE_NAME);
        // A log viewer that shares read/write but not delete blocks renames.
        let viewer = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&active)
            .unwrap();

        for _ in 0..16 {
            logger.log(record(LogLevel::Info, "core.tick").field("padding", "x".repeat(60)));
        }
        drop(viewer);

        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(fs::metadata(&active).unwrap().len() <= 1000);
        let events: Vec<_> = lines(&active)
            .iter()
            .map(|line| line["event"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(events[0], "logger.rotation_failed");
        assert_eq!(events.last().unwrap(), "core.tick");
    }
}
