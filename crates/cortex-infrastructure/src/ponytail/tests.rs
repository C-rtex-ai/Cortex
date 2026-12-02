use super::*;

struct Profile {
    home: PathBuf,
    path: Vec<PathBuf>,
}

impl ExecutableLocator for Profile {
    fn search_path(&self) -> Vec<PathBuf> {
        self.path.clone()
    }

    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
        match folder {
            KnownFolder::UserProfile => Some(self.home.clone()),
            KnownFolder::RoamingAppData => Some(self.home.join("AppData/Roaming")),
            KnownFolder::LocalAppData => Some(self.home.join("AppData/Local")),
        }
    }
}

fn files(home: &Path, with_node: bool) -> PonytailFiles {
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    if with_node {
        fs::write(bin.join("node.exe"), "").unwrap();
    }
    PonytailFiles::with_environment(
        Arc::new(Profile {
            home: home.to_path_buf(),
            path: vec![bin],
        }),
        None,
        None,
    )
}

fn write(home: &Path, relative: &str, text: &str) {
    let path = home.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn find<'a>(report: &'a PonytailReport, runtime_id: &str) -> &'a Integration {
    report
        .integrations
        .iter()
        .find(|integration| integration.runtime_id == runtime_id)
        .unwrap()
}

#[test]
fn a_bare_profile_has_nothing_installed_and_full_as_default() {
    let dir = tempfile::tempdir().unwrap();
    let report = files(dir.path(), true).report();
    assert_eq!(report.integrations.len(), 6);
    assert!(report.integrations.iter().all(|integration| !integration.installed));
    assert!(report.integrations.iter().all(|integration| integration.problem.is_none()));
    assert_eq!(report.active_mode, None);
    assert_eq!(report.default_mode, "full");
    assert!(!report.ledger.found);
}

#[test]
fn claude_code_reads_version_enabled_and_node_hooks() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(
        home,
        ".claude/plugins/installed_plugins.json",
        r#"{"version":2,"plugins":{"ponytail@ponytail":[{"scope":"user","version":"5.3.3"}]}}"#,
    );
    write(home, ".claude/settings.json", r#"{"enabledPlugins":{"ponytail@ponytail":true}}"#);
    write(home, ".claude/.ponytail-active", "ultra\n");
    let claude = files(home, true).report();
    let found = find(&claude, "claude-code");
    assert!(found.installed && found.enabled && found.working());
    assert_eq!(found.version.as_deref(), Some("5.3.3"));
    assert_eq!(found.hooks, HookState::Active);
    assert_eq!(claude.active_mode.as_deref(), Some("ultra"));

    let without_node = files(&home.join("other"), false);
    write(&home.join("other"), ".claude/plugins/installed_plugins.json", r#"{"plugins":{"ponytail@ponytail":[{"version":"5.3.3"}]}}"#);
    let report = without_node.report();
    let found = find(&report, "claude-code");
    assert!(!found.enabled, "not in enabledPlugins");
    assert_eq!(found.hooks, HookState::NodeMissing);
}

#[test]
fn a_corrupt_file_is_an_integration_problem_not_a_guess() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), ".claude/plugins/installed_plugins.json", "{not json");
    let report = files(dir.path(), true).report();
    let found = find(&report, "claude-code");
    assert!(!found.installed);
    assert!(found.problem.as_deref().unwrap().contains("not valid JSON"));
}

#[test]
fn codex_needs_its_hooks_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(
        home,
        ".codex/config.toml",
        "[marketplaces.ponytail]\nsource_type = \"git\"\n\n[plugins.\"ponytail@ponytail\"]\nenabled = true\n\n[hooks.state]\n",
    );
    fs::create_dir_all(home.join(".codex/plugins/cache/ponytail/ponytail/5.3.3")).unwrap();
    fs::create_dir_all(home.join(".codex/plugins/cache/ponytail/ponytail/5.10.0")).unwrap();
    let ponytail = files(home, true);
    let report = ponytail.report();
    let found = find(&report, "codex");
    assert!(found.installed && found.enabled);
    assert_eq!(found.version.as_deref(), Some("5.10.0"));
    assert_eq!(found.hooks, HookState::Untrusted);
    assert!(!found.working());

    write(
        home,
        ".codex/config.toml",
        "[plugins.\"ponytail@ponytail\"]\nenabled = true\n\n[hooks.state.\"ponytail@ponytail:session_start\"]\ntrusted_hash = \"abc\"\n",
    );
    assert_eq!(find(&ponytail.report(), "codex").hooks, HookState::Active);
}

#[test]
fn npm_plugins_cursor_hooks_and_antigravity_are_found_in_their_files() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(home, ".config/opencode/opencode.jsonc", "{\n // mine\n \"plugin\": [\"@dietrichgebert/ponytail\"]\n}");
    write(home, ".config/kilo/kilo.jsonc", "{ \"plugin\": [] }");
    write(home, ".cursor/hooks.json", r#"{"hooks":{"sessionStart":[{"command":"node C:/ponytail/hooks/ponytail-activate.js"}]}}"#);
    write(home, ".gemini/config/config.json", r#"{"plugins":{"ponytail":{"installedFrom":{}}}}"#);
    write(home, ".gemini/config/plugins/ponytail/plugin.json", r#"{"version":"5.3.2"}"#);
    let report = files(home, false).report();
    assert!(find(&report, "opencode").working());
    assert!(!find(&report, "kilo").installed);
    let cursor = find(&report, "cursor");
    assert!(cursor.installed && !cursor.can_install);
    assert_eq!(cursor.hooks, HookState::NodeMissing);
    let antigravity = find(&report, "antigravity");
    assert_eq!(antigravity.mechanism, Mechanism::Skills);
    assert!(antigravity.working() && antigravity.outdated());
}

/// What the real CLIs wrote on 2026-12-02: `kilo plugin --global` adds to
/// kilo/opencode.json, and `agy plugin install <url>` clones the plugin
/// without listing it in config.json, its version in .claude-plugin.
#[test]
fn kilo_and_antigravity_are_found_where_their_clis_really_write() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(home, ".config/kilo/kilo.jsonc", "{ \"privacy_mode\": false }");
    write(home, ".config/kilo/opencode.json", "{\n  \"plugin\": [\n    \"@dietrichgebert/ponytail\"\n  ]\n}");
    write(home, ".gemini/config/config.json", r#"{"plugins":{"flutter":{}}}"#);
    write(home, ".gemini/config/plugins/ponytail/plugin.json", r#"{"name":"ponytail"}"#);
    write(home, ".gemini/config/plugins/ponytail/.claude-plugin/plugin.json", r#"{"version":"5.3.3"}"#);
    let report = files(home, true).report();
    assert!(find(&report, "kilo").working());
    let antigravity = find(&report, "antigravity");
    assert!(antigravity.working());
    assert_eq!(antigravity.version.as_deref(), Some("5.3.3"));
    let ponytail = files(home, true);
    assert!(ponytail.install_commands("kilo", Path::new("kilo.exe")).is_empty(), "nothing to install again");
}

#[test]
fn the_ledger_sums_tasks_per_project_and_keeps_the_last_row_of_a_task() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(
        home,
        ".config/ponytail/band/C__a.csv",
        "key,started,project,name,cost_usd,turns,agent_minutes,tokens_total,tokens_output,reuse_pct,reused,new,callers_open,tests,level,model\n\
         t1,2026-11-27 16:25,C:\\a,\"fix, \"\"quoted\"\"\nname\",1.50,3,2.5,1000,10,,0,0,0,passed,full,claude-opus-5-5\n\
         t1,2026-11-27 16:25,C:\\a,later row,2.00,4,3.0,2000,20,,0,0,0,passed,full,\n\
         t2,2026-11-28 09:00,C:\\a,second,0.50,1,0.5,500,5,,0,0,0,not run,lite,\n",
    );
    write(
        home,
        ".config/ponytail/band/C__b.csv",
        "key,started,project,name,cost_usd,turns,agent_minutes,tokens_total,tokens_output,reuse_pct,reused,new,callers_open,tests,level,model\r\n\
         t3,2026-11-29 10:00,C:\\b,,1.00,2,1.0,100,1,,0,0,0,not run,full,\r\n",
    );
    write(home, ".config/ponytail/band/notes.txt", "ignored");
    let ledger = files(home, true).report().ledger;
    assert!(ledger.found);
    assert_eq!(ledger.totals.tasks, 3);
    assert!((ledger.totals.cost_usd - 3.5).abs() < 1e-9);
    assert_eq!(ledger.totals.turns, 7);
    assert_eq!(ledger.totals.tokens_total, 2600);
    assert_eq!(ledger.totals.last_started.as_deref(), Some("2026-11-29 10:00"));
    assert_eq!(ledger.projects[0].project, "C:\\b");
    assert_eq!(ledger.projects[1].totals.tasks, 2);
    assert_eq!(ledger.recent.iter().map(|task| task.key.as_str()).collect::<Vec<_>>(), ["t3", "t2", "t1"]);
    assert_eq!(ledger.recent[2].name, "later row");
}

#[test]
fn csv_fields_keep_commas_quotes_and_newlines() {
    let rows = parse_csv("a,\"b,c\",\"d\"\"e\"\n\"x\ny\",z");
    assert_eq!(rows, vec![vec!["a", "b,c", "d\"e"], vec!["x\ny", "z"]]);
}

#[test]
fn install_commands_use_each_cli_and_skip_known_marketplaces() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let ponytail = files(home, true);
    let exe = Path::new("C:/bin/claude.exe");
    let args = |commands: Vec<CommandSpec>| -> Vec<String> {
        commands.iter().map(|command| command.args.join(" ")).collect()
    };
    assert_eq!(
        args(ponytail.install_commands("claude-code", exe)),
        [
            "plugin marketplace add DietrichGebert/ponytail --scope user",
            "plugin install ponytail@ponytail --scope user"
        ]
    );
    write(home, ".claude/plugins/known_marketplaces.json", r#"{"ponytail":{}}"#);
    write(home, ".claude/plugins/installed_plugins.json", r#"{"plugins":{"ponytail@ponytail":[{"version":"5.3.2"}]}}"#);
    assert_eq!(
        args(ponytail.install_commands("claude-code", exe)),
        ["plugin marketplace update ponytail", "plugin update ponytail@ponytail --scope user"]
    );
    assert_eq!(
        args(ponytail.install_commands("codex", exe)),
        ["plugin marketplace add DietrichGebert/ponytail", "plugin add ponytail@ponytail"]
    );
    assert_eq!(args(ponytail.install_commands("kilo", exe)), ["plugin @dietrichgebert/ponytail --global"]);
    assert_eq!(args(ponytail.install_commands("opencode", exe)), ["plugin add @dietrichgebert/ponytail"]);
    assert!(ponytail.install_commands("cursor", exe).is_empty());
    let first = &ponytail.install_commands("antigravity", exe)[0];
    assert_eq!(first.executable, exe);
    assert_eq!(first.args, ["plugin", "install", "https://github.com/DietrichGebert/ponytail"]);
}

/// A project install reaches one project: Cortex reports it, and still offers
/// the user install; a user install that is off is turned on, not reinstalled;
/// nothing missing means no command (and no button).
#[test]
fn claude_code_scopes_decide_enabled_and_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let project = home.join("work");
    write(home, ".claude/plugins/known_marketplaces.json", r#"{"ponytail":{}}"#);
    write(home, "work/.claude/settings.json", r#"{"enabledPlugins":{"ponytail@ponytail":true}}"#);
    let entries = |extra: &str| {
        format!(
            r#"{{"plugins":{{"ponytail@ponytail":[{{"scope":"project","projectPath":{},"version":"5.3.3"}}{extra}]}}}}"#,
            serde_json::to_string(&project).unwrap()
        )
    };
    write(home, ".claude/plugins/installed_plugins.json", &entries(""));
    let ponytail = files(home, true);
    let args = |runtime: &str| -> Vec<String> {
        ponytail
            .install_commands(runtime, Path::new("claude.exe"))
            .iter()
            .map(|command| command.args.join(" "))
            .collect()
    };
    let report = ponytail.report();
    let found = find(&report, "claude-code");
    assert!(found.installed && !found.enabled && found.can_install);
    assert_eq!(found.scopes, [format!("project {}", project.display())]);
    assert_eq!(args("claude-code"), ["plugin install ponytail@ponytail --scope user"]);

    write(home, ".claude/plugins/installed_plugins.json", &entries(r#",{"scope":"user","version":"5.3.3"}"#));
    write(home, ".claude/settings.json", r#"{"enabledPlugins":{"ponytail@ponytail":false}}"#);
    assert_eq!(find(&ponytail.report(), "claude-code").scopes[1], "user (disabled)");
    assert_eq!(args("claude-code"), ["plugin enable ponytail@ponytail --scope user"]);

    write(home, ".claude/settings.json", r#"{"enabledPlugins":{"ponytail@ponytail":true}}"#);
    let report = ponytail.report();
    let found = find(&report, "claude-code");
    assert!(found.working() && !found.can_install);
    assert!(args("claude-code").is_empty());
}

#[test]
fn the_default_mode_comes_from_the_environment_then_the_config() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(home, "AppData/Roaming/ponytail/config.json", r#"{"defaultMode":"lite"}"#);
    assert_eq!(files(home, true).report().default_mode, "lite");
    let from_env = PonytailFiles::with_environment(
        Arc::new(Profile {
            home: home.to_path_buf(),
            path: Vec::new(),
        }),
        None,
        Some("ultra".into()),
    );
    assert_eq!(from_env.report().default_mode, "ultra");
}
