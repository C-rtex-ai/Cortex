use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};

use super::*;

fn cid() -> CorrelationId {
    serde_json::from_str("\"call\"").unwrap()
}

/// Serves fixed bytes per address.
struct Files(HashMap<&'static str, Vec<u8>>);

impl Fetch for Files {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        self.0
            .get(url)
            .map(|bytes| Box::new(Cursor::new(bytes.clone())) as Box<dyn Read>)
            .ok_or_else(|| "the server answered 404".to_owned())
    }
}

fn pinned(url: &'static str, bytes: &[u8]) -> Download {
    let digest: &'static str = Box::leak(hex(&Sha256::digest(bytes)).into_boxed_str());
    Download {
        url,
        sha256: digest,
        bytes: bytes.len() as u64,
    }
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn an_install_keeps_only_checked_files_and_only_the_cli_and_its_dlls() {
    let temp = tempfile::tempdir().unwrap();
    let whisper = Whisper::in_dir(temp.path().join("whisper"));
    let archive = zip_of(&[
        ("Release/whisper-cli.exe", b"MZ cli"),
        ("Release/ggml.dll", b"MZ dll"),
        ("Release/whisper-server.exe", b"MZ other"),
        ("../evil.dll", b"MZ escape"),
        ("Release/README.md", b"text"),
    ]);
    let model = b"model bytes".to_vec();
    let binaries = pinned("https://example.test/bin.zip", &archive);
    let model_file = pinned("https://example.test/model.bin", &model);
    let files = Files(HashMap::from([(binaries.url, archive), (model_file.url, model)]));
    let last = Cell::new((0, 0));

    whisper
        .install_from(&files, [&binaries, &model_file], &|done, total| last.set((done, total)), &cid())
        .unwrap();

    assert!(whisper.installed());
    let bin = whisper.dir().join("bin");
    let mut names: Vec<String> = fs::read_dir(&bin)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["ggml.dll", "whisper-cli.exe"]);
    assert!(!temp.path().join("evil.dll").exists());
    assert!(!whisper.dir().join(".download").exists());
    let total = binaries.bytes + model_file.bytes;
    assert_eq!(last.get(), (total, total));
}

#[test]
fn a_file_whose_digest_differs_is_refused_and_nothing_counts_as_installed() {
    let temp = tempfile::tempdir().unwrap();
    let whisper = Whisper::in_dir(temp.path().join("whisper"));
    let archive = zip_of(&[("whisper-cli.exe", b"MZ")]);
    let binaries = pinned("https://example.test/bin.zip", &archive);
    let mut model_file = pinned("https://example.test/model.bin", b"model");
    model_file.sha256 = "00";
    let files = Files(HashMap::from([
        (binaries.url, archive),
        (model_file.url, b"model".to_vec()),
    ]));

    let error = whisper
        .install_from(&files, [&binaries, &model_file], &|_, _| {}, &cid())
        .unwrap_err();

    assert_eq!(error.code(), SPEECH_INSTALL_FAILED);
    assert!(!whisper.installed());
    assert!(!whisper.dir().join(".download").join("ggml-small-q5_1.part").exists());
}

#[test]
fn a_failed_download_names_the_cause_and_transcribing_without_whisper_is_unavailable() {
    let temp = tempfile::tempdir().unwrap();
    let whisper = Whisper::in_dir(temp.path().join("whisper"));
    let binaries = pinned("https://example.test/missing.zip", b"x");
    let error = whisper
        .install_from(&Files(HashMap::new()), [&binaries, &binaries], &|_, _| {}, &cid())
        .unwrap_err();
    assert!(error.message().contains("404"), "{}", error.message());

    let error = whisper
        .transcribe(&temp.path().join("a.wav"), &[], &cid())
        .unwrap_err();
    assert_eq!(error.code(), SPEECH_UNAVAILABLE);
}

#[test]
fn the_prompt_lists_whole_names_within_its_limit() {
    assert_eq!(
        whisper_prompt(&["Builder".into(), " ".into(), "src/auth.rs\n".into()]),
        "Builder, src/auth.rs"
    );
    let many: Vec<String> = (0..200).map(|index| format!("agent-{index}")).collect();
    let prompt = whisper_prompt(&many);
    assert!(prompt.chars().count() <= MAX_PROMPT_CHARS);
    assert!(prompt.ends_with(char::is_numeric));
}

fn wav(rate: u32, channels: u16, bits: u16, samples: usize) -> Vec<u8> {
    let data = samples * usize::from(bits / 8) * usize::from(channels);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&((36 + data) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(channels) * u32::from(bits / 8)).to_le_bytes());
    bytes.extend_from_slice(&(channels * bits / 8).to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data as u32).to_le_bytes());
    bytes.resize(44 + data, 0);
    bytes
}

#[test]
fn only_a_16_khz_mono_pcm_wav_of_an_allowed_size_is_dictation() {
    assert!(is_dictation_wav(&wav(16_000, 1, 16, 16_000)));
    assert!(!is_dictation_wav(&wav(44_100, 1, 16, 100)));
    assert!(!is_dictation_wav(&wav(16_000, 2, 16, 100)));
    assert!(!is_dictation_wav(&wav(16_000, 1, 8, 100)));
    assert!(!is_dictation_wav(&wav(16_000, 1, 16, 4 * 60 * 16_000)));
    assert!(!is_dictation_wav(b"not a wav at all, but long enough to have a header......"));
}

const WEBM: [u8; 8] = [0x1A, 0x45, 0xDF, 0xA3, 1, 2, 3, 4];

#[test]
fn a_clip_is_kept_by_id_and_read_back_only_by_a_plain_id() {
    let temp = tempfile::tempdir().unwrap();
    let clips = VoiceClips::in_data_dir(temp.path());

    let id = clips.save(&WEBM, &cid()).unwrap();

    assert!(is_voice_id(&id));
    assert_eq!(clips.read(&id, &cid()).unwrap(), WEBM);
    for bad in ["../secrets", "0123456789abcdef0123456789abcde/", ""] {
        assert_eq!(clips.read(bad, &cid()).unwrap_err().code(), "voice.clip_not_found");
    }
    for refused in [&b""[..], b"MZ not audio", &vec![0x1A; MAX_CLIP_BYTES + 1]] {
        assert_eq!(clips.save(refused, &cid()).unwrap_err().code(), "voice.invalid_clip");
    }
}

#[test]
fn only_the_newest_clips_are_kept() {
    let temp = tempfile::tempdir().unwrap();
    let clips = VoiceClips::in_data_dir(temp.path());
    let first = clips.save(&WEBM, &cid()).unwrap();
    // Older than every clip that follows, whatever the clock's resolution.
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
    File::options()
        .write(true)
        .open(clips.path(&first))
        .unwrap()
        .set_modified(old)
        .unwrap();
    for _ in 1..CLIPS_KEPT {
        clips.save(&WEBM, &cid()).unwrap();
    }
    assert!(clips.read(&first, &cid()).is_ok());

    let last = clips.save(b"OggS clip", &cid()).unwrap();

    assert!(clips.read(&first, &cid()).is_err());
    assert!(clips.read(&last, &cid()).is_ok());
    assert_eq!(fs::read_dir(temp.path().join("chat-audio")).unwrap().count(), CLIPS_KEPT);
}

/// Downloads the real component into this user's data directory and
/// transcribes the WAV files named by `CORTEX_TEST_WAVS` (`;`-separated).
#[test]
#[ignore = "downloads about 200 MB and runs whisper-cli"]
fn the_real_component_installs_and_transcribes() {
    let whisper = Whisper::for_user(&cid()).unwrap();
    whisper.install(&|_, _| {}, &cid()).unwrap();
    assert!(whisper.installed());
    for wav in std::env::var("CORTEX_TEST_WAVS").unwrap_or_default().split(';').filter(|path| !path.is_empty()) {
        let started = Instant::now();
        let text = whisper
            .transcribe(Path::new(wav), &["Builder".to_owned(), "auth.service.ts".to_owned()], &cid())
            .unwrap();
        println!("{wav} ({} ms): {text}", started.elapsed().as_millis());
        assert!(!text.trim().is_empty());
    }
}
