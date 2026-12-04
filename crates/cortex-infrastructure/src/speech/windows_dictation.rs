//! Windows speech recognition, the fallback of the dictation when local
//! Whisper is not installed (WIT-48). It listens to the default microphone
//! itself, from [`listen`] to [`Listening::stop`], on a thread of its own that
//! owns the recognizer. Windows' dictation grammar runs on Microsoft's online
//! service, so it needs "Online speech recognition" turned on in Windows.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::SpeechRecognition::{
    SpeechContinuousRecognitionCompletedEventArgs, SpeechContinuousRecognitionResultGeneratedEventArgs,
    SpeechContinuousRecognitionSession, SpeechRecognitionResultStatus, SpeechRecognizer,
};

use super::{speech_failed, unavailable};

/// Windows has not been allowed to use online speech recognition.
const SPEECH_PRIVACY_POLICY_NOT_ACCEPTED: i32 = 0x8004_5509_u32 as i32;
const ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;
/// Longer than the longest clip, so only the person ends a dictation.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(4 * 60);
/// How long a start or a stop may take before it counts as failed.
const STEP_TIMEOUT: Duration = Duration::from_secs(20);

enum Stop {
    Finish,
    Cancel,
}

/// A dictation that listens now.
pub struct Listening {
    stop: Sender<Stop>,
    done: Receiver<Result<String, String>>,
}

/// Starts listening to the default microphone; refused, with what to do,
/// when Windows cannot.
pub fn listen(correlation_id: &CorrelationId) -> Result<Listening, CortexError> {
    let (started_tx, started_rx) = mpsc::channel::<Result<(), windows::core::Error>>();
    let (stop_tx, stop_rx) = mpsc::channel::<Stop>();
    let (done_tx, done_rx) = mpsc::channel::<Result<String, String>>();
    thread::Builder::new()
        .name("cortex-dictation".to_owned())
        .spawn(move || run(&started_tx, &stop_rx, &done_tx))
        .map_err(|error| speech_failed(&error.to_string(), correlation_id))?;
    match started_rx.recv_timeout(STEP_TIMEOUT) {
        Ok(Ok(())) => Ok(Listening {
            stop: stop_tx,
            done: done_rx,
        }),
        Ok(Err(error)) => Err(refused(&error, correlation_id)),
        Err(_) => Err(speech_failed(
            "Windows speech recognition did not start",
            correlation_id,
        )),
    }
}

impl Listening {
    /// Stops listening and returns what was recognized.
    pub fn stop(self, correlation_id: &CorrelationId) -> Result<String, CortexError> {
        let _ = self.stop.send(Stop::Finish);
        match self.done.recv_timeout(STEP_TIMEOUT) {
            Ok(Ok(text)) => Ok(text),
            Ok(Err(detail)) => Err(speech_failed(&detail, correlation_id)),
            Err(_) => Err(speech_failed(
                "Windows speech recognition did not stop",
                correlation_id,
            )),
        }
    }

    /// Stops listening and drops what was recognized.
    pub fn cancel(self) {
        let _ = self.stop.send(Stop::Cancel);
    }
}

fn run(
    started: &Sender<Result<(), windows::core::Error>>,
    stop: &Receiver<Stop>,
    done: &Sender<Result<String, String>>,
) {
    let parts = Arc::new(Mutex::new(Vec::<String>::new()));
    let ended = Arc::new(Mutex::new(None::<SpeechRecognitionResultStatus>));
    // The recognizer must live as long as its session.
    let (_recognizer, session) = match start(&parts, &ended) {
        Ok(started_session) => {
            let _ = started.send(Ok(()));
            started_session
        }
        Err(error) => {
            let _ = started.send(Err(error));
            return;
        }
    };
    // The window may go away without a stop: the channel closing ends it.
    let request = stop.recv().unwrap_or(Stop::Cancel);
    let result = match request {
        Stop::Cancel => session.CancelAsync().and_then(|action| action.get()),
        Stop::Finish => session.StopAsync().and_then(|action| action.get()),
    };
    if matches!(request, Stop::Cancel) {
        return;
    }
    let status = *ended.lock().unwrap_or_else(PoisonError::into_inner);
    let outcome = match (result, status) {
        (Err(error), _) => Err(error.message()),
        (Ok(()), Some(status))
            if status != SpeechRecognitionResultStatus::Success
                && status != SpeechRecognitionResultStatus::UserCanceled =>
        {
            Err(status_text(status).to_owned())
        }
        (Ok(()), _) => Ok(parts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .join(" ")),
    };
    let _ = done.send(outcome);
}

fn start(
    parts: &Arc<Mutex<Vec<String>>>,
    ended: &Arc<Mutex<Option<SpeechRecognitionResultStatus>>>,
) -> windows::core::Result<(SpeechRecognizer, SpeechContinuousRecognitionSession)> {
    let recognizer = SpeechRecognizer::new()?;
    let compiled = recognizer.CompileConstraintsAsync()?.get()?;
    if compiled.Status()? != SpeechRecognitionResultStatus::Success {
        return Err(windows::core::Error::new(
            windows::core::HRESULT(0x8000_4005_u32 as i32),
            status_text(compiled.Status()?),
        ));
    }
    let session = recognizer.ContinuousRecognitionSession()?;
    session.SetAutoStopSilenceTimeout(TimeSpan {
        Duration: i64::try_from(SILENCE_TIMEOUT.as_nanos() / 100).unwrap_or(i64::MAX),
    })?;
    let heard = Arc::clone(parts);
    session.ResultGenerated(&TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionResultGeneratedEventArgs,
    >::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            let result = args.Result()?;
            if result.Status()? == SpeechRecognitionResultStatus::Success {
                let text = result.Text()?.to_string();
                if !text.trim().is_empty() {
                    heard.lock().unwrap_or_else(PoisonError::into_inner).push(text);
                }
            }
        }
        Ok(())
    }))?;
    let status = Arc::clone(ended);
    session.Completed(&TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionCompletedEventArgs,
    >::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            *status.lock().unwrap_or_else(PoisonError::into_inner) = Some(args.Status()?);
        }
        Ok(())
    }))?;
    session.StartAsync()?.get()?;
    Ok((recognizer, session))
}

fn status_text(status: SpeechRecognitionResultStatus) -> &'static str {
    match status {
        SpeechRecognitionResultStatus::TopicLanguageNotSupported
        | SpeechRecognitionResultStatus::GrammarLanguageMismatch => {
            "the Windows speech language is not supported for dictation"
        }
        SpeechRecognitionResultStatus::AudioQualityFailure => "the audio was too poor to recognize",
        SpeechRecognitionResultStatus::NetworkFailure => "Windows could not reach its speech service",
        SpeechRecognitionResultStatus::MicrophoneUnavailable => "the microphone is unavailable",
        SpeechRecognitionResultStatus::TimeoutExceeded
        | SpeechRecognitionResultStatus::PauseLimitExceeded => "the dictation timed out",
        _ => "Windows speech recognition failed",
    }
}

fn refused(error: &windows::core::Error, correlation_id: &CorrelationId) -> CortexError {
    match error.code().0 {
        SPEECH_PRIVACY_POLICY_NOT_ACCEPTED => unavailable(
            "Windows online speech recognition is off",
            "Turn it on in Windows Settings > Privacy & security > Speech, or install local Whisper.",
            correlation_id,
        ),
        ACCESS_DENIED => unavailable(
            "Windows does not let Cortex use the microphone",
            "Allow desktop apps to use the microphone in Windows Settings > Privacy & security > Microphone.",
            correlation_id,
        ),
        _ => unavailable(
            &format!("Windows speech recognition is unavailable: {}", error.message()),
            "Install local Whisper, or set up a Windows speech language.",
            correlation_id,
        ),
    }
}
