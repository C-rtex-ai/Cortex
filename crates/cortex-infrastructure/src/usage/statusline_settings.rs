//! Idempotently attaches a Cortex quota bridge while preserving CLI settings.

use std::path::Path;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use serde_json::{Map, Value, json};

/// Whom the CLI's status line runs after `configure`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    /// This bridge (or nothing: the CLI never ran here).
    Attached,
    /// The bridge of another Cortex data directory, whose script still exists:
    /// taking it over would leave that Cortex without limits, and a test or a
    /// second profile would point the person's CLI at a folder that may go
    /// away (QA B-01). Holds that script's path.
    Elsewhere(String),
}

/// The script a Cortex bridge command runs: `-File <path>` or
/// `-Command "& '<path>'"`.
fn bridge_script(command: &str) -> Option<&str> {
    const SCRIPT_END: &str = "statusline_bridge.ps1";
    let end = command.find(SCRIPT_END)? + SCRIPT_END.len();
    let head = &command[..end];
    let start = head
        .rfind("-File ")
        .map(|at| at + "-File ".len())
        .or_else(|| head.rfind("& '").map(|at| at + "& '".len()))?;
    Some(head[start..].trim())
}

pub fn configure(
    filesystem: &dyn FilesystemPort,
    settings_path: &Path,
    command: &str,
    original_path: &Path,
    enabled: Option<bool>,
    correlation_id: &CorrelationId,
) -> Result<Attachment, CortexError> {
    let bytes = filesystem.read_file(settings_path, correlation_id)?;
    let directory = settings_path.parent().unwrap_or_else(|| Path::new("."));
    // A CLI that never ran here has no settings directory: Cortex creates none.
    if bytes.is_none() && !filesystem.is_directory(directory, correlation_id)? {
        return Ok(Attachment::Attached);
    }
    let mut settings = match bytes {
        Some(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(|_| {
            CortexError::new(
                "usage.settings_unreadable",
                ErrorCategory::User,
                format!(
                    "{} is not valid JSON; the CLI settings were left unchanged",
                    settings_path.display()
                ),
                correlation_id,
            )
        })?,
        None => Value::Object(Map::new()),
    };
    let Some(root) = settings.as_object_mut() else {
        return Err(CortexError::new(
            "usage.settings_unreadable",
            ErrorCategory::User,
            format!(
                "{} must contain a JSON object; the CLI settings were left unchanged",
                settings_path.display()
            ),
            correlation_id,
        ));
    };
    let mut status = root.remove("statusLine").unwrap_or_else(|| json!({}));
    if !status.is_object() {
        status = json!({});
    }
    let current = status["command"].as_str().map(str::to_owned);
    // Already attached: the file is left byte for byte as the user keeps it
    // (a rewrite would sort its keys and reformat it at every start).
    if current.as_deref() == Some(command)
        && enabled.is_none_or(|enabled| status["enabled"].as_bool() == Some(enabled))
    {
        return Ok(Attachment::Attached);
    }
    // A bridge whose script is gone (a deleted test folder) is replaced.
    if let Some(script) = current
        .as_deref()
        .filter(|current| *current != command)
        .and_then(bridge_script)
        && filesystem
            .read_file(Path::new(script), correlation_id)?
            .is_some()
    {
        return Ok(Attachment::Elsewhere(script.to_owned()));
    }
    let is_bridge = |cmd: &str| cmd == command || cmd.contains("statusline_bridge.ps1");
    let original = if current.as_deref().map_or(false, is_bridge) {
        filesystem
            .read_file(original_path, correlation_id)?
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|saved| saved["command"].as_str().map(str::to_owned))
            .filter(|cmd| !is_bridge(cmd))
    } else {
        current
    };
    let original_json = serde_json::to_vec(&json!({ "command": original }))
        .expect("serializing a fixed JSON object cannot fail");
    filesystem.create_dir_all(
        original_path.parent().unwrap_or_else(|| Path::new(".")),
        correlation_id,
    )?;
    filesystem.write_file_atomic(original_path, &original_json, correlation_id)?;

    let status = status.as_object_mut().expect("status was made an object");
    status.insert("type".to_owned(), Value::String("command".to_owned()));
    status.insert("command".to_owned(), Value::String(command.to_owned()));
    if let Some(enabled) = enabled {
        status.insert("enabled".to_owned(), Value::Bool(enabled));
    }
    root.insert("statusLine".to_owned(), Value::Object(status.clone()));
    let output =
        serde_json::to_vec_pretty(&settings).expect("serializing a JSON value cannot fail");
    filesystem.write_file_atomic(settings_path, &output, correlation_id)?;
    Ok(Attachment::Attached)
}

/// Gives the CLI back the status line it had before `configure`, when the
/// bridge `command` still holds it: the uninstall calls this (QA B-01). Any
/// other command is the person's own and stays. Returns whether it changed.
pub fn release(
    filesystem: &dyn FilesystemPort,
    settings_path: &Path,
    command: &str,
    original_path: &Path,
    correlation_id: &CorrelationId,
) -> Result<bool, CortexError> {
    let Some(bytes) = filesystem.read_file(settings_path, correlation_id)? else {
        return Ok(false);
    };
    let Ok(mut settings) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(false);
    };
    let Some(root) = settings.as_object_mut() else {
        return Ok(false);
    };
    if root
        .get("statusLine")
        .and_then(|status| status.get("command"))
        .and_then(Value::as_str)
        != Some(command)
    {
        return Ok(false);
    }
    let original = filesystem
        .read_file(original_path, correlation_id)?
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|saved| saved["command"].as_str().map(str::to_owned));
    match (original, root.get_mut("statusLine").and_then(Value::as_object_mut)) {
        (Some(original), Some(status)) => {
            status.insert("command".to_owned(), Value::String(original));
        }
        // Cortex wrote the whole entry: the CLI had none.
        _ => {
            root.remove("statusLine");
        }
    }
    let output =
        serde_json::to_vec_pretty(&settings).expect("serializing a JSON value cannot fail");
    filesystem.write_file_atomic(settings_path, &output, correlation_id)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cortex_domain::testing::{FakeFilesystem, SequentialIds};

    use super::*;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("usage-settings"))
    }

    #[test]
    fn preserves_existing_settings_and_status_line_command_across_restarts() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let original_path = PathBuf::from("C:/cortex/usage/original.json");
        let command = "powershell -File C:/cortex/usage/bridge.ps1";
        filesystem.put(
            settings_path.clone(),
            br#"{"theme":"dark","statusLine":{"type":"command","command":"user-status"}}"#,
        );

        configure(
            &filesystem,
            &settings_path,
            command,
            &original_path,
            None,
            &cid(),
        )
        .unwrap();
        configure(
            &filesystem,
            &settings_path,
            command,
            &original_path,
            None,
            &cid(),
        )
        .unwrap();

        let settings: Value =
            serde_json::from_slice(&filesystem.file(&settings_path).unwrap()).unwrap();
        let original: Value =
            serde_json::from_slice(&filesystem.file(&original_path).unwrap()).unwrap();
        assert_eq!(settings["theme"], "dark");
        assert_eq!(settings["statusLine"]["command"], command);
        assert_eq!(original["command"], "user-status");
    }

    #[test]
    fn a_live_bridge_of_another_data_directory_is_left_alone() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let other = "C:/Users/a/AppData/Local/Cortex/usage/claude_statusline_bridge.ps1";
        let kept = format!(
            r#"{{"statusLine":{{"type":"command","command":"powershell -NoProfile -ExecutionPolicy Bypass -File {other}"}}}}"#
        );
        filesystem.put(settings_path.clone(), kept.as_bytes());
        filesystem.put(PathBuf::from(other), b"# bridge");
        let original_path = PathBuf::from("C:/Temp/test/usage/original.json");

        let attached = configure(
            &filesystem,
            &settings_path,
            "powershell -NoProfile -ExecutionPolicy Bypass -File C:/Temp/test/usage/claude_statusline_bridge.ps1",
            &original_path,
            None,
            &cid(),
        )
        .unwrap();

        assert_eq!(attached, Attachment::Elsewhere(other.to_owned()));
        assert_eq!(filesystem.file(&settings_path).unwrap(), kept.as_bytes());
        assert_eq!(filesystem.file(&original_path), None);
    }

    #[test]
    fn a_bridge_whose_script_is_gone_is_replaced_and_kept_out_of_the_original() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let original_path = PathBuf::from("C:/cortex/usage/original.json");
        let command = "powershell -NoProfile -ExecutionPolicy Bypass -File C:/cortex/usage/claude_statusline_bridge.ps1";
        filesystem.put(
            settings_path.clone(),
            br#"{"statusLine":{"type":"command","command":"powershell -NoProfile -ExecutionPolicy Bypass -Command \"& 'C:/Temp/gone dir/usage/claude_statusline_bridge.ps1'\""}}"#,
        );
        filesystem.put(original_path.clone(), br#"{"command":"user-status"}"#);

        let attached =
            configure(&filesystem, &settings_path, command, &original_path, None, &cid()).unwrap();

        let settings: Value =
            serde_json::from_slice(&filesystem.file(&settings_path).unwrap()).unwrap();
        let original: Value =
            serde_json::from_slice(&filesystem.file(&original_path).unwrap()).unwrap();
        assert_eq!(attached, Attachment::Attached);
        assert_eq!(settings["statusLine"]["command"], command);
        assert_eq!(original["command"], "user-status");
    }

    #[test]
    fn the_release_gives_back_the_original_or_removes_what_cortex_wrote() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let original_path = PathBuf::from("C:/cortex/usage/original.json");
        filesystem.put(
            settings_path.clone(),
            br#"{"theme":"dark","statusLine":{"type":"command","command":"bridge"}}"#,
        );
        filesystem.put(original_path.clone(), br#"{"command":"user-status"}"#);

        assert!(release(&filesystem, &settings_path, "bridge", &original_path, &cid()).unwrap());
        let settings: Value =
            serde_json::from_slice(&filesystem.file(&settings_path).unwrap()).unwrap();
        assert_eq!(settings["theme"], "dark");
        assert_eq!(settings["statusLine"]["command"], "user-status");
        // The person's own command now: a second release leaves it.
        assert!(!release(&filesystem, &settings_path, "bridge", &original_path, &cid()).unwrap());

        filesystem.put(
            settings_path.clone(),
            br#"{"statusLine":{"type":"command","command":"bridge","enabled":true}}"#,
        );
        filesystem.put(original_path.clone(), br#"{"command":null}"#);
        assert!(release(&filesystem, &settings_path, "bridge", &original_path, &cid()).unwrap());
        let settings: Value =
            serde_json::from_slice(&filesystem.file(&settings_path).unwrap()).unwrap();
        assert!(settings.get("statusLine").is_none());
    }

    #[test]
    fn invalid_settings_are_not_overwritten() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let original_path = PathBuf::from("C:/cortex/usage/original.json");
        filesystem.put(settings_path.clone(), b"not JSON");

        assert!(
            configure(
                &filesystem,
                &settings_path,
                "bridge",
                &original_path,
                None,
                &cid()
            )
            .is_err()
        );
        assert_eq!(filesystem.file(&settings_path).unwrap(), b"not JSON");
    }

    #[test]
    fn an_attached_status_line_leaves_the_file_untouched() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/settings.json");
        let kept = br#"{ "z": 1, "statusLine": { "type": "command", "command": "bridge" } }"#;
        filesystem.put(settings_path.clone(), kept);

        configure(
            &filesystem,
            &settings_path,
            "bridge",
            &PathBuf::from("C:/cortex/usage/original.json"),
            None,
            &cid(),
        )
        .unwrap();

        assert_eq!(filesystem.file(&settings_path).unwrap(), kept);
    }

    #[test]
    fn a_cli_that_never_ran_here_gets_no_settings() {
        let filesystem = FakeFilesystem::default();
        let settings_path = PathBuf::from("C:/user/.gemini/antigravity-cli/settings.json");

        configure(
            &filesystem,
            &settings_path,
            "bridge",
            &PathBuf::from("C:/cortex/usage/original.json"),
            Some(true),
            &cid(),
        )
        .unwrap();

        assert_eq!(filesystem.file(&settings_path), None);
    }

    #[test]
    fn enables_the_antigravity_status_line_callback() {
        // Antigravity ran here once (its directory exists) but kept no settings.
        let filesystem = FakeFilesystem::with_directories(["C:/user"]);
        let settings_path = PathBuf::from("C:/user/antigravity.json");
        let original_path = PathBuf::from("C:/cortex/usage/antigravity-original.json");

        configure(
            &filesystem,
            &settings_path,
            "bridge",
            &original_path,
            Some(true),
            &cid(),
        )
        .unwrap();

        let settings: Value =
            serde_json::from_slice(&filesystem.file(&settings_path).unwrap()).unwrap();
        assert_eq!(settings["statusLine"]["type"], "command");
        assert_eq!(settings["statusLine"]["command"], "bridge");
        assert_eq!(settings["statusLine"]["enabled"], true);
    }
}
