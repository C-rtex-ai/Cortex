//! Idempotently attaches a Cortex quota bridge while preserving CLI settings.

use std::path::Path;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use serde_json::{Map, Value, json};

pub fn configure(
    filesystem: &dyn FilesystemPort,
    settings_path: &Path,
    command: &str,
    original_path: &Path,
    enabled: Option<bool>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let bytes = filesystem.read_file(settings_path, correlation_id)?;
    let directory = settings_path.parent().unwrap_or_else(|| Path::new("."));
    // A CLI that never ran here has no settings directory: Cortex creates none.
    if bytes.is_none() && !filesystem.is_directory(directory, correlation_id)? {
        return Ok(());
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
        return Ok(());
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
    filesystem.write_file_atomic(settings_path, &output, correlation_id)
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
