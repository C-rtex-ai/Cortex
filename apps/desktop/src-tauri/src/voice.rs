//! The voice of the chats (WIT-48): dictation into the message field and the
//! voice clips kept with the messages.
//!
//! The window records the microphone itself. With local Whisper installed it
//! sends the finished recording (a 16 kHz WAV) to [`transcribe_voice`];
//! without it, Windows speech recognition listens from [`start_dictation`] to
//! [`stop_dictation`]. The clip that plays back in the chat is the window's
//! own recording, kept by [`save_voice_clip`]. Audio crosses the bridge as
//! raw bytes, never as JSON.

use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};

use cortex_bootstrap::speech::{self, VoiceClips, Whisper};
use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::dto::ErrorDto;
use crate::state::CoreState;

/// The header that carries the dictation's vocabulary: a JSON list of
/// strings, percent-encoded (a header holds ASCII only).
const VOCABULARY_HEADER: &str = "cortex-vocabulary";
/// The most names of the vocabulary that are read.
const MAX_VOCABULARY: usize = 200;

/// What the voice commands share across calls.
#[derive(Default)]
pub struct VoiceState {
    install: Mutex<Install>,
    #[cfg(windows)]
    listening: Mutex<Option<speech::windows_dictation::Listening>>,
}

#[derive(Default, Clone)]
struct Install {
    running: bool,
    done: u64,
    total: u64,
    error: Option<ErrorDto>,
}

/// How dictation works now.
#[derive(Debug, Serialize)]
pub struct SpeechStatusDto {
    /// `whisper`, `windows` (the fallback, untried until a dictation starts)
    /// or `none`.
    pub engine: &'static str,
    pub installing: bool,
    pub install_done: u64,
    pub install_total: u64,
    /// Why the last install of Whisper failed, until the next one starts.
    pub install_error: Option<ErrorDto>,
}

fn error(error: &cortex_application::CortexError) -> ErrorDto {
    ErrorDto::from(error)
}

fn whisper() -> Result<Whisper, ErrorDto> {
    Whisper::for_user(&cortex_bootstrap::new_correlation_id()).map_err(|e| error(&e))
}

#[tauri::command]
pub fn speech_status(voice: State<'_, VoiceState>) -> SpeechStatusDto {
    let install = voice.install.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let engine = if whisper().is_ok_and(|whisper| whisper.installed()) {
        "whisper"
    } else if cfg!(windows) {
        "windows"
    } else {
        "none"
    };
    SpeechStatusDto {
        engine,
        installing: install.running,
        install_done: install.done,
        install_total: install.total,
        install_error: install.error,
    }
}

/// Starts installing local Whisper in the background; [`speech_status`]
/// follows it. A second call while one runs does nothing.
#[tauri::command]
pub fn install_whisper<R: Runtime>(app: AppHandle<R>, voice: State<'_, VoiceState>) -> Result<(), ErrorDto> {
    let whisper = whisper()?;
    {
        let mut install = voice.install.lock().unwrap_or_else(PoisonError::into_inner);
        if install.running {
            return Ok(());
        }
        *install = Install {
            running: true,
            ..Install::default()
        };
    }
    std::thread::spawn(move || {
        let voice = app.state::<VoiceState>();
        let progress = |done: u64, total: u64| {
            let mut install = voice.install.lock().unwrap_or_else(PoisonError::into_inner);
            install.done = done;
            install.total = total;
        };
        let outcome = whisper.install(&progress, &cortex_bootstrap::new_correlation_id());
        let mut install = voice.install.lock().unwrap_or_else(PoisonError::into_inner);
        install.running = false;
        install.error = outcome.err().map(|e| error(&e));
    });
    Ok(())
}

/// The text Whisper hears in the WAV of the request's body.
#[tauri::command]
pub async fn transcribe_voice(request: Request<'_>) -> Result<String, ErrorDto> {
    let correlation_id = cortex_bootstrap::new_correlation_id();
    let wav = match request.body() {
        InvokeBody::Raw(bytes) if speech::is_dictation_wav(bytes) => bytes.clone(),
        _ => {
            return Err(error(&speech::speech_failed(
                "the recording is not a 16 kHz mono WAV of three minutes at most",
                &correlation_id,
            )));
        }
    };
    let vocabulary = request
        .headers()
        .get(VOCABULARY_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(vocabulary)
        .unwrap_or_default();
    let whisper = whisper()?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = std::env::temp_dir().join(format!("cortex-dictation-{correlation_id}.wav"));
        std::fs::write(&path, &wav)
            .map_err(|e| speech::speech_failed(&e.to_string(), &correlation_id))
            .and_then(|()| whisper.transcribe(&path, &vocabulary, &correlation_id))
            .inspect(|_| {
                let _ = std::fs::remove_file(&path);
            })
            .map_err(|e| {
                let _ = std::fs::remove_file(&path);
                error(&e)
            })
    })
    .await
    .map_err(|e| ErrorDto::task_failed(&e))?
}

/// The names of a percent-encoded JSON list; nothing when it is not one.
fn vocabulary(header: &str) -> Vec<String> {
    let mut bytes = Vec::with_capacity(header.len());
    let raw = header.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        let hex = |at: usize| raw.get(at).and_then(|byte| (*byte as char).to_digit(16));
        match (raw[index], hex(index + 1), hex(index + 2)) {
            (b'%', Some(high), Some(low)) => {
                bytes.push((high * 16 + low) as u8);
                index += 3;
            }
            (byte, ..) => {
                bytes.push(byte);
                index += 1;
            }
        }
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&text)
        .map(|mut names| {
            names.truncate(MAX_VOCABULARY);
            names
        })
        .unwrap_or_default()
}

/// Starts Windows speech recognition on the default microphone.
#[tauri::command]
pub async fn start_dictation<R: Runtime>(app: AppHandle<R>) -> Result<(), ErrorDto> {
    tauri::async_runtime::spawn_blocking(move || listen(&app))
        .await
        .map_err(|e| ErrorDto::task_failed(&e))?
}

#[cfg(windows)]
fn listen<R: Runtime>(app: &AppHandle<R>) -> Result<(), ErrorDto> {
    let voice = app.state::<VoiceState>();
    let mut listening = voice.listening.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(previous) = listening.take() {
        previous.cancel();
    }
    let started = speech::windows_dictation::listen(&cortex_bootstrap::new_correlation_id())
        .map_err(|e| error(&e))?;
    *listening = Some(started);
    Ok(())
}

#[cfg(not(windows))]
fn listen<R: Runtime>(_app: &AppHandle<R>) -> Result<(), ErrorDto> {
    Err(error(&speech::unavailable(
        "Speech recognition needs Windows or local Whisper",
        "Install local Whisper.",
        &cortex_bootstrap::new_correlation_id(),
    )))
}

/// Stops the Windows dictation and returns what it heard.
#[tauri::command]
pub async fn stop_dictation<R: Runtime>(app: AppHandle<R>) -> Result<String, ErrorDto> {
    tauri::async_runtime::spawn_blocking(move || finish(&app))
        .await
        .map_err(|e| ErrorDto::task_failed(&e))?
}

#[cfg(windows)]
fn finish<R: Runtime>(app: &AppHandle<R>) -> Result<String, ErrorDto> {
    let correlation_id = cortex_bootstrap::new_correlation_id();
    let listening = app
        .state::<VoiceState>()
        .listening
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    match listening {
        Some(listening) => listening.stop(&correlation_id).map_err(|e| error(&e)),
        None => Err(error(&speech::speech_failed("no dictation was listening", &correlation_id))),
    }
}

#[cfg(not(windows))]
fn finish<R: Runtime>(_app: &AppHandle<R>) -> Result<String, ErrorDto> {
    Ok(String::new())
}

/// Drops a Windows dictation that listens, if any.
#[tauri::command]
pub fn cancel_dictation(voice: State<'_, VoiceState>) {
    #[cfg(windows)]
    if let Some(listening) = voice.listening.lock().unwrap_or_else(PoisonError::into_inner).take() {
        listening.cancel();
    }
    #[cfg(not(windows))]
    let _ = voice;
}

/// Keeps the recorded clip of the request's body (WebM or Ogg audio) in the
/// workspace and returns its id.
#[tauri::command]
pub async fn save_voice_clip(state: State<'_, CoreState>, request: Request<'_>) -> Result<String, ErrorDto> {
    let clips = VoiceClips::in_data_dir(&state.data_dir()?);
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        InvokeBody::Json(_) => Vec::new(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        clips
            .save(&bytes, &cortex_bootstrap::new_correlation_id())
            .map_err(|e| error(&e))
    })
    .await
    .map_err(|e| ErrorDto::task_failed(&e))?
}

/// The bytes of a kept clip.
#[tauri::command]
pub async fn read_voice_clip(state: State<'_, CoreState>, id: String) -> Result<Response, ErrorDto> {
    let clips = VoiceClips::in_data_dir(&state.data_dir()?);
    tauri::async_runtime::spawn_blocking(move || {
        clips
            .read(&id, &cortex_bootstrap::new_correlation_id())
            .map(Response::new)
            .map_err(|e| error(&e))
    })
    .await
    .map_err(|e| ErrorDto::task_failed(&e))?
}

/// `cortex-desktop --install-whisper`: what the installer runs when its
/// "Local Whisper" option is ticked. Prints nothing a GUI build could show;
/// the exit code says whether it worked.
pub fn install_for_installer() -> ExitCode {
    let correlation_id = cortex_bootstrap::new_correlation_id();
    match Whisper::for_user(&correlation_id).and_then(|whisper| whisper.install(&|_, _| {}, &correlation_id)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("{}", failure.message());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vocabulary_header_is_a_percent_encoded_json_list() {
        assert_eq!(
            vocabulary("%5B%22Builder%22%2C%22auth.ts%22%2C%22Jo%C3%A3o%22%5D"),
            ["Builder", "auth.ts", "João"]
        );
        assert!(vocabulary("%5Bnot json").is_empty());
        assert!(vocabulary("%FF%FE").is_empty());
        assert!(vocabulary("%").is_empty());
        let many = format!("[{}]", vec!["\"a\""; 300].join(","));
        assert_eq!(vocabulary(&many).len(), MAX_VOCABULARY);
    }
}
