// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use infokiosk_protocol::{InstanceId, Language, PageId};
use infokiosk_server::config::{
    BACKUP_DIR, CONFIG_FILE, CURRENT_VERSION, ConfigError, ConfigStore, SECRETS_FILE, Secrets,
    User, Users, is_valid_id, load_secrets, load_users, new_id, save_secrets, save_users,
    set_value,
};
use tempfile::TempDir;

const SAMPLE: &str = r#"# kiosk in the hallway
version = 1

[general]
language = "en"
time_zone = "Europe/Berlin"
blank_timeout_seconds = 600 # ten minutes

[[pages]]
id = "home"
title = "Home"

[[pages.panes]]
id = "a1b2c3d4e5f6"
type = "demo-http"
settings = { url = "https://example.org/news.txt", interval_seconds = 600 }

[[pages.panes]]
id = "0f0f0f0f0f0f"
type = "clock"
enabled = false

[[pages]]
id = "school"
title = "Schule"
enabled = false
"#;

fn dir_with(config: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join(CONFIG_FILE), config).unwrap();
    dir
}

fn read_config(dir: &Path) -> String {
    fs::read_to_string(dir.join(CONFIG_FILE)).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn invalid_paths(error: ConfigError) -> Vec<String> {
    match error {
        ConfigError::Invalid { errors, .. } => errors.0.into_iter().map(|e| e.path).collect(),
        other => panic!("expected validation errors, got {other}"),
    }
}

#[test]
fn first_start_writes_the_default() {
    let dir = TempDir::new().unwrap();
    let store = ConfigStore::open(dir.path()).unwrap();

    let config = store.current();
    assert_eq!(config.version, CURRENT_VERSION);
    assert_eq!(config.general.language, Language::De);
    assert_eq!(config.general.time_zone, "Europe/Berlin");
    assert!(config.pages.is_empty());
    assert_eq!(mode(&dir.path().join(CONFIG_FILE)), 0o644);
}

#[test]
fn loads_pages_and_panes_in_file_order() {
    let dir = dir_with(SAMPLE);
    let config = ConfigStore::open(dir.path()).unwrap().current();

    assert_eq!(config.general.language, Language::En);
    assert_eq!(config.general.blank_timeout_seconds, 600);
    let ids: Vec<_> = config.pages.iter().map(|p| p.id.0.as_str()).collect();
    assert_eq!(ids, ["home", "school"]);
    assert!(!config.pages[1].enabled);

    let panes = &config.pages[0].panes;
    assert_eq!(panes[0].pane_type, "demo-http");
    assert!(panes[0].enabled);
    assert_eq!(
        panes[0].settings["url"].as_str(),
        Some("https://example.org/news.txt")
    );
    assert_eq!(panes[1].id, InstanceId("0f0f0f0f0f0f".into()));
    assert!(!panes[1].enabled);
    assert!(panes[1].settings.is_empty());
}

#[test]
fn update_keeps_comments_and_formatting() {
    let dir = dir_with(SAMPLE);
    let mut store = ConfigStore::open(dir.path()).unwrap();

    let config = store
        .update(|doc| set_value(&mut doc["general"]["blank_timeout_seconds"], 900))
        .unwrap();

    assert_eq!(config.general.blank_timeout_seconds, 900);
    let expected = SAMPLE.replace("= 600 # ten minutes", "= 900 # ten minutes");
    assert_eq!(read_config(dir.path()), expected);
    assert_eq!(ConfigStore::open(dir.path()).unwrap().current(), config);
}

#[test]
fn rejected_update_changes_nothing() {
    let dir = dir_with(SAMPLE);
    let mut store = ConfigStore::open(dir.path()).unwrap();
    let receiver = store.subscribe();
    let before = store.current();

    let error = store
        .update(|doc| set_value(&mut doc["general"]["blank_timeout_seconds"], 1))
        .unwrap_err();

    assert_eq!(invalid_paths(error), ["general.blank_timeout_seconds"]);
    assert_eq!(store.current(), before);
    assert_eq!(read_config(dir.path()), SAMPLE);
    assert!(!receiver.has_changed().unwrap());

    // the failed edit must not leak into the next one
    store
        .update(|doc| set_value(&mut doc["general"]["language"], "de"))
        .unwrap();
    assert_eq!(store.current().general.blank_timeout_seconds, 600);
}

#[test]
fn reports_every_invalid_field() {
    let config = SAMPLE
        .replace(
            "blank_timeout_seconds = 600",
            "blank_timeout_seconds = 100000",
        )
        .replace(
            "time_zone = \"Europe/Berlin\"",
            "time_zone = \"Mars/Olympus\"",
        )
        .replace("id = \"school\"", "id = \"home\"")
        .replace("title = \"Schule\"", "title = \"\"")
        .replace("id = \"0f0f0f0f0f0f\"", "id = \"a1b2c3d4e5f6\"")
        .replace("type = \"demo-http\"", "type = \"Wetter\"");
    let dir = dir_with(&config);

    let error = ConfigStore::open(dir.path()).unwrap_err();

    assert_eq!(
        invalid_paths(error),
        [
            "general.time_zone",
            "general.blank_timeout_seconds",
            "pages[0].panes[0].type",
            "pages[0].panes[1].id",
            "pages[1].id",
            "pages[1].title",
        ]
    );
}

#[test]
fn pane_settings_are_checked_by_the_pane_type() {
    let config = |pane: &str| {
        format!(
            "version = 1\n[general]\nlanguage = \"de\"\ntime_zone = \"UTC\"\nblank_timeout_seconds = 300\n[[pages]]\nid = \"home\"\ntitle = \"Home\"\n[[pages.panes]]\nid = \"p1\"\n{pane}\n"
        )
    };
    let cases = [
        ("type = \"radio\"", "pages[0].panes[0].type"),
        ("type = \"demo-http\"", "pages[0].panes[0].settings.url"),
        (
            "type = \"demo-http\"\nsettings = { url = \"ftp://example.org\" }",
            "pages[0].panes[0].settings.url",
        ),
        (
            "type = \"demo-http\"\nsettings = { url = \"https://example.org\", interval_seconds = 0 }",
            "pages[0].panes[0].settings.interval_seconds",
        ),
        (
            "type = \"demo-http\"\nsettings = { url = \"https://example.org\", token = \"x\" }",
            "pages[0].panes[0].settings.token",
        ),
        (
            "type = \"clock\"\nsettings = { color = \"red\" }",
            "pages[0].panes[0].settings.color",
        ),
        ("type = \"clock\"\ntitle = \" \"", "pages[0].panes[0].title"),
    ];
    for (pane, path) in cases {
        let dir = dir_with(&config(pane));
        let error = ConfigStore::open(dir.path()).unwrap_err();
        assert_eq!(invalid_paths(error), [path], "{pane}");
    }
    let dir = dir_with(&config("type = \"clock\"\ntitle = \"Uhr im Flur\""));
    let config = ConfigStore::open(dir.path()).unwrap().current();
    assert_eq!(
        config.pages[0].panes[0].title.as_deref(),
        Some("Uhr im Flur")
    );
}

#[test]
fn rejects_unknown_keys() {
    let dir = dir_with(&SAMPLE.replace("[general]\n", "[general]\ntimezone = \"UTC\"\n"));

    let error = ConfigStore::open(dir.path()).unwrap_err();

    assert!(matches!(&error, ConfigError::Parse { .. }), "{error}");
    assert!(error.to_string().contains("timezone"), "{error}");
}

#[test]
fn rejects_invalid_ids() {
    for id in ["", "-home", "Home", "home page", "über", &"a".repeat(33)] {
        assert!(!is_valid_id(id), "{id:?}");
    }
    for id in ["home", "a", "page-2", &"a".repeat(32)] {
        assert!(is_valid_id(id), "{id:?}");
    }
}

#[test]
fn new_ids_are_valid_and_distinct() {
    let a = new_id();
    let b = new_id();
    assert_eq!(a.len(), 12);
    assert!(is_valid_id(&a));
    assert_ne!(a, b);
}

#[test]
fn migrates_v0_with_backup_and_keeps_comments() {
    let v0 = "# old kiosk\n\n[general]\nlanguage = \"de\"\ntimezone = \"Europe/Berlin\" # local time\nblank_timeout_seconds = 300\n";
    let dir = dir_with(v0);

    let config = ConfigStore::open(dir.path()).unwrap().current();

    assert_eq!(config.version, 1);
    assert_eq!(config.general.time_zone, "Europe/Berlin");
    let migrated = read_config(dir.path());
    assert!(migrated.contains("# old kiosk\n"), "{migrated}");
    assert!(
        migrated.contains("time_zone = \"Europe/Berlin\" # local time"),
        "{migrated}"
    );
    assert!(migrated.contains("version = 1"), "{migrated}");

    let backup_dir = dir.path().join(BACKUP_DIR);
    assert_eq!(mode(&backup_dir), 0o700);
    let backups: Vec<_> = fs::read_dir(&backup_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    let name = backups[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        name.starts_with("config.v0.") && name.ends_with(".toml"),
        "{name}"
    );
    assert_eq!(fs::read_to_string(&backups[0]).unwrap(), v0);

    // already migrated: no second backup
    ConfigStore::open(dir.path()).unwrap();
    assert_eq!(fs::read_dir(&backup_dir).unwrap().count(), 1);
}

#[test]
fn refuses_a_newer_version_and_leaves_the_file_alone() {
    let newer = SAMPLE.replace("version = 1", "version = 99");
    let dir = dir_with(&newer);

    let error = ConfigStore::open(dir.path()).unwrap_err();

    assert!(
        matches!(error, ConfigError::TooNew { found: 99, .. }),
        "{error}"
    );
    assert_eq!(read_config(dir.path()), newer);
    assert!(!dir.path().join(BACKUP_DIR).exists());
}

#[test]
fn subscribers_see_accepted_updates() {
    let dir = dir_with(SAMPLE);
    let mut store = ConfigStore::open(dir.path()).unwrap();
    let mut receiver = store.subscribe();

    store
        .update(|doc| set_value(&mut doc["pages"][1]["enabled"], true))
        .unwrap();

    assert!(receiver.has_changed().unwrap());
    let seen = receiver.borrow_and_update().clone();
    assert!(seen.pages[1].enabled);
    assert_eq!(seen.pages[1].id, PageId("school".into()));
}

#[test]
fn secrets_round_trip_privately() {
    let dir = TempDir::new().unwrap();
    assert_eq!(load_secrets(dir.path()).unwrap(), Secrets::default());

    let mut secrets = Secrets::default();
    let mut caldav = toml::Table::new();
    caldav.insert("password".into(), "hunter2".into());
    secrets.0.insert(InstanceId("a1b2c3d4e5f6".into()), caldav);
    save_secrets(dir.path(), &secrets).unwrap();

    assert_eq!(mode(&dir.path().join(SECRETS_FILE)), 0o600);
    assert_eq!(load_secrets(dir.path()).unwrap(), secrets);

    secrets
        .0
        .insert(InstanceId("Bad ID".into()), toml::Table::new());
    assert!(save_secrets(dir.path(), &secrets).is_err());
}

#[test]
fn users_round_trip_and_are_validated() {
    let dir = TempDir::new().unwrap();
    assert!(load_users(dir.path()).unwrap().users.is_empty());

    let admin = User {
        name: "admin".into(),
        password_hash: "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".into(),
        must_change: true,
    };
    let users = Users {
        users: vec![admin.clone()],
    };
    save_users(dir.path(), &users).unwrap();
    assert_eq!(load_users(dir.path()).unwrap(), users);

    let invalid = Users {
        users: vec![
            admin.clone(),
            User {
                password_hash: "plain".into(),
                ..admin
            },
        ],
    };
    let error = save_users(dir.path(), &invalid).unwrap_err();
    assert_eq!(
        invalid_paths(error),
        ["users[1].name", "users[1].password_hash"]
    );
}
