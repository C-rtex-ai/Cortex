//! Speech for the dictation of the chats (WIT-48) and the voice clips kept
//! with the messages.
//!
//! The engine is local Whisper (whisper.cpp) when its component is installed:
//! the Windows installer downloads it by default, and the app installs it
//! again on request, with the same code ([`Whisper::install`]). Both files are
//! pinned by their SHA-256, so a download is kept only when it is exactly the
//! file this build expects. Without Whisper the desktop falls back to Windows
//! speech recognition ([`windows_dictation`]).

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::voice::is_voice_id;
use sha2::{Digest, Sha256};

use crate::dirs::CortexDirs;

#[cfg(windows)]
pub mod windows_dictation;

#[cfg(test)]
mod tests;

/// One pinned file of the Whisper component.
#[derive(Debug, Clone, Copy)]
pub struct Download {
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// The CPU build of whisper.cpp, release `b5907`.
pub const WHISPER_BINARIES: Download = Download {
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    bytes: 9_168_428,
};

/// The multilingual `small` model, quantized (q5_1), at a fixed revision.
pub const WHISPER_MODEL: Download = Download {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    bytes: 190_085_487,
};

const WHISPER_DIR: &str = "whisper";
const BIN_DIR: &str = "bin";
const CLI: &str = "whisper-cli.exe";
const MODEL_FILE: &str = "ggml-small-q5_1.bin";
/// Written last by an install, so a half-done one never counts as installed.
const MARKER: &str = "installed.json";
/// The longest a transcription may run: a three-minute clip on a slow CPU.
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(240);
/// The most of the vocabulary handed to Whisper as its prompt.
const MAX_PROMPT_CHARS: usize = 400;
/// A 16 kHz mono 16-bit WAV of the longest clip, with room for the header.
pub const MAX_WAV_BYTES: usize = 3 * 60 * 16_000 * 2 + 4_096 + 64_000;

pub const SPEECH_UNAVAILABLE: &str = "speech.unavailable";
pub const SPEECH_INSTALL_FAILED: &str = "speech.install_failed";
pub const SPEECH_FAILED: &str = "speech.failed";

/// The Whisper component, in `<dir>`: `bin/whisper-cli.exe` with its DLLs and
/// the model beside `bin`.
#[derive(Debug, Clone)]
pub struct Whisper {
    dir: PathBuf,
}

impl Whisper {
    /// The component of this Windows user: `whisper` in the default data
    /// directory, where the installer puts it, whatever workspace is open.
    pub fn for_user(correlation_id: &CorrelationId) -> Result<Self, CortexError> {
        Ok(Self::in_dir(
            CortexDirs::default_data_dir(correlation_id)?.join(WHISPER_DIR),
        ))
    }

    pub fn in_dir(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn cli(&self) -> PathBuf {
        self.dir.join(BIN_DIR).join(CLI)
    }

    fn model(&self) -> PathBuf {
        self.dir.join(MODEL_FILE)
    }

    /// Whether a finished install is there.
    pub fn installed(&self) -> bool {
        self.dir.join(MARKER).is_file() && self.cli().is_file() && self.model().is_file()
    }

    /// Downloads and checks both files, then puts them in place; `progress`
    /// gets the bytes done and the bytes in all. An install already there is
    /// kept. A failed one leaves nothing that counts as installed.
    pub fn install(
        &self,
        progress: &dyn Fn(u64, u64),
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.install_from(
            &HttpFetch::new(),
            [&WHISPER_BINARIES, &WHISPER_MODEL],
            progress,
            correlation_id,
        )
    }

    pub(crate) fn install_from(
        &self,
        fetch: &dyn Fetch,
        [binaries, model_file]: [&Download; 2],
        progress: &dyn Fn(u64, u64),
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.installed() {
            return Ok(());
        }
        let failed = |error: io::Error| install_failed(&error.to_string(), correlation_id);
        let staging = self.dir.join(".download");
        fs::create_dir_all(&staging).map_err(failed)?;
        let total = binaries.bytes + model_file.bytes;
        let zip = staging.join("whisper-bin-x64.zip");
        fetch_checked(fetch, binaries, &zip, &|done| progress(done, total), correlation_id)?;
        let model = staging.join(MODEL_FILE);
        fetch_checked(
            fetch,
            model_file,
            &model,
            &|done| progress(binaries.bytes + done, total),
            correlation_id,
        )?;
        let _ = fs::remove_file(self.dir.join(MARKER));
        let bin = self.dir.join(BIN_DIR);
        let _ = fs::remove_dir_all(&bin);
        fs::create_dir_all(&bin).map_err(failed)?;
        extract_binaries(&zip, &bin, correlation_id)?;
        fs::rename(&model, self.model()).map_err(failed)?;
        fs::write(
            self.dir.join(MARKER),
            format!(
                "{{\"binaries\":\"{}\",\"model\":\"{}\"}}\n",
                binaries.sha256, model_file.sha256
            ),
        )
        .map_err(failed)?;
        let _ = fs::remove_dir_all(&staging);
        if !self.installed() {
            return Err(install_failed(
                &format!("the download has no {CLI}"),
                correlation_id,
            ));
        }
        Ok(())
    }

    /// The text spoken in `wav` (16 kHz mono PCM), language detected.
    /// `vocabulary` (names of agents, files, tasks) is the prompt that helps
    /// Whisper spell them as Cortex does.
    pub fn transcribe(
        &self,
        wav: &Path,
        vocabulary: &[String],
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        if !self.installed() {
            return Err(unavailable(
                "Local Whisper is not installed",
                "Install local Whisper from the chat, or turn on Windows online speech recognition.",
                correlation_id,
            ));
        }
        let threads = thread::available_parallelism().map_or(4, |count| count.get().min(8));
        let mut command = Command::new(self.cli());
        command
            .arg("-m")
            .arg(self.model())
            .arg("-f")
            .arg(wav)
            .args(["-l", "auto", "-nt", "-np", "-t", &threads.to_string()]);
        let prompt = whisper_prompt(vocabulary);
        if !prompt.is_empty() {
            command.arg("--prompt").arg(prompt);
        }
        command
            .current_dir(self.dir.join(BIN_DIR))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = run_with_timeout(command, TRANSCRIBE_TIMEOUT)
            .map_err(|error| speech_failed(&error, correlation_id))?;
        if !output.success {
            let tail: String = output.stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
            return Err(speech_failed(
                &format!("whisper-cli failed: {tail}"),
                correlation_id,
            ));
        }
        Ok(output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" "))
    }
}

/// The vocabulary as one line, cut at [`MAX_PROMPT_CHARS`] on a whole name.
fn whisper_prompt(vocabulary: &[String]) -> String {
    let mut prompt = String::new();
    for word in vocabulary {
        let word: String = word.chars().filter(|c| !c.is_control()).collect();
        let word = word.trim();
        if word.is_empty() {
            continue;
        }
        if prompt.chars().count() + word.chars().count() + 2 > MAX_PROMPT_CHARS {
            break;
        }
        if !prompt.is_empty() {
            prompt.push_str(", ");
        }
        prompt.push_str(word);
    }
    prompt
}

struct ProcessOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

/// Runs `command` to its end, killing it after `timeout`.
fn run_with_timeout(mut command: Command, timeout: Duration) -> Result<ProcessOutput, String> {
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("it ran longer than {} s", timeout.as_secs()));
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    };
    Ok(ProcessOutput {
        success: status.success(),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Where the component's files come from: the network, or the tests' files.
pub(crate) trait Fetch {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String>;
}

struct HttpFetch {
    agent: ureq::Agent,
}

impl HttpFetch {
    fn new() -> Self {
        // GitHub and Hugging Face both redirect to their file hosts; the
        // digest, not the host, decides whether a file is kept.
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(60))
            .redirects(5);
        if let Ok(tls) = native_tls::TlsConnector::new() {
            builder = builder.tls_connector(Arc::new(tls));
        }
        Self {
            agent: builder.build(),
        }
    }
}

impl Fetch for HttpFetch {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        let response = self.agent.get(url).call().map_err(|error| match error {
            ureq::Error::Status(status, _) => format!("the server answered {status}"),
            ureq::Error::Transport(transport) => transport.to_string(),
        })?;
        Ok(Box::new(response.into_reader()))
    }
}

/// Downloads `file` to `to` and keeps it only when its size and SHA-256 are
/// the pinned ones.
fn fetch_checked(
    fetch: &dyn Fetch,
    file: &Download,
    to: &Path,
    progress: &dyn Fn(u64),
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if digest_of(to).is_some_and(|digest| digest == file.sha256) {
        progress(file.bytes);
        return Ok(());
    }
    let mut reader = fetch
        .open(file.url)
        .map_err(|error| install_failed(&format!("download failed: {error}"), correlation_id))?;
    let partial = to.with_extension("part");
    let mut out = File::create(&partial)
        .map_err(|error| install_failed(&error.to_string(), correlation_id))?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| install_failed(&format!("download failed: {error}"), correlation_id))?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > file.bytes {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])
            .map_err(|error| install_failed(&error.to_string(), correlation_id))?;
        progress(done);
    }
    drop(out);
    let digest = hex(&hasher.finalize());
    if done != file.bytes || digest != file.sha256 {
        let _ = fs::remove_file(&partial);
        return Err(install_failed(
            "a downloaded file is not the one Cortex expects (size or SHA-256 differ)",
            correlation_id,
        ));
    }
    fs::rename(&partial, to).map_err(|error| install_failed(&error.to_string(), correlation_id))
}

fn digest_of(path: &Path) -> Option<String> {
    let mut reader = BufReader::new(File::open(path).ok()?);
    let mut hasher = Sha256::new();
    io::copy(&mut reader, &mut hasher).ok()?;
    Some(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Copies the executables and DLLs of the archive into `bin`, flat; nothing
/// else is taken, and no entry may name a path outside it.
fn extract_binaries(zip: &Path, bin: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
    let failed = |error: &dyn std::fmt::Display| install_failed(&error.to_string(), correlation_id);
    let file = File::open(zip).map_err(|error| failed(&error))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| failed(&error))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| failed(&error))?;
        let Some(name) = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if entry.is_dir() || !(lower.ends_with(".dll") || lower == CLI) {
            continue;
        }
        let mut out = File::create(bin.join(&name)).map_err(|error| failed(&error))?;
        io::copy(&mut entry, &mut out).map_err(|error| failed(&error))?;
    }
    Ok(())
}

/// Whether `bytes` look like a 16 kHz mono 16-bit PCM WAV of an allowed size.
pub fn is_dictation_wav(bytes: &[u8]) -> bool {
    bytes.len() > 44
        && bytes.len() <= MAX_WAV_BYTES
        && &bytes[0..4] == b"RIFF"
        && &bytes[8..12] == b"WAVE"
        && u16::from_le_bytes([bytes[20], bytes[21]]) == 1
        && u16::from_le_bytes([bytes[22], bytes[23]]) == 1
        && u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) == 16_000
        && u16::from_le_bytes([bytes[34], bytes[35]]) == 16
}

/// The voice clips of a workspace: `<data>/chat-audio/<id>.webm`. Only the
/// newest [`CLIPS_KEPT`] stay, as many as the main group keeps posts.
#[derive(Debug, Clone)]
pub struct VoiceClips {
    dir: PathBuf,
}

/// The most clips kept.
pub const CLIPS_KEPT: usize = 300;
/// The largest clip: three minutes of Opus is well under 2 MB.
pub const MAX_CLIP_BYTES: usize = 8 * 1024 * 1024;
const CLIP_EXTENSION: &str = "webm";

impl VoiceClips {
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("chat-audio"),
        }
    }

    /// Keeps a recorded clip (WebM or Ogg audio) and returns its id. The
    /// oldest clips beyond [`CLIPS_KEPT`] leave.
    pub fn save(&self, bytes: &[u8], correlation_id: &CorrelationId) -> Result<String, CortexError> {
        let audio = bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) || bytes.starts_with(b"OggS");
        if bytes.is_empty() || bytes.len() > MAX_CLIP_BYTES || !audio {
            return Err(CortexError::new(
                "voice.invalid_clip",
                ErrorCategory::User,
                "The recording is not a voice clip Cortex can keep",
                correlation_id,
            )
            .with_remediation("Record the message again (three minutes at most)."));
        }
        let failed = |error: io::Error| storage_failed(&error, correlation_id);
        fs::create_dir_all(&self.dir).map_err(failed)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let path = self.path(&id);
        let partial = path.with_extension("part");
        fs::write(&partial, bytes).map_err(failed)?;
        fs::rename(&partial, &path).map_err(failed)?;
        self.prune(&id);
        Ok(id)
    }

    /// The bytes of clip `id`.
    pub fn read(&self, id: &str, correlation_id: &CorrelationId) -> Result<Vec<u8>, CortexError> {
        let missing = || {
            CortexError::new(
                "voice.clip_not_found",
                ErrorCategory::User,
                "This voice clip is no longer kept",
                correlation_id,
            )
            .with_remediation("Only the newest 300 voice clips are kept; the text of the message stays.")
        };
        if !is_voice_id(id) {
            return Err(missing());
        }
        fs::read(self.path(id)).map_err(|_| missing())
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.{CLIP_EXTENSION}"))
    }

    /// Removes the oldest clips beyond [`CLIPS_KEPT`]; never `keep`.
    fn prune(&self, keep: &str) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut clips: Vec<(SystemTime, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let path = entry.path();
                path.extension().is_some_and(|ext| ext == CLIP_EXTENSION)
                    && path
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .is_some_and(|stem| is_voice_id(stem) && stem != keep)
            })
            .map(|entry| {
                let modified = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                (modified, entry.path())
            })
            .collect();
        if clips.len() < CLIPS_KEPT {
            return;
        }
        clips.sort();
        for (_, path) in clips.iter().take(clips.len() + 1 - CLIPS_KEPT) {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn unavailable(message: &str, remediation: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(SPEECH_UNAVAILABLE, ErrorCategory::Integration, message.to_owned(), correlation_id)
        .with_remediation(remediation.to_owned())
}

fn install_failed(detail: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        SPEECH_INSTALL_FAILED,
        ErrorCategory::Integration,
        format!("Local Whisper could not be installed: {detail}"),
        correlation_id,
    )
    .with_remediation("Check the internet connection and try again.")
}

pub fn speech_failed(detail: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        SPEECH_FAILED,
        ErrorCategory::Integration,
        format!("The recording could not be transcribed: {detail}"),
        correlation_id,
    )
    .with_remediation("Record again, or type the message.")
}

fn storage_failed(error: &io::Error, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "voice.storage_failed",
        ErrorCategory::Internal,
        format!("The voice clip could not be kept: {error}"),
        correlation_id,
    )
}
