use super::*;

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

#[test]
fn password_line_matches_mosquitto_passwd() {
    let salt: [u8; 12] = STANDARD
        .decode("8ByG83gjOOd8TqHW")
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        mosquitto_password_line("nidoo", "correct horse", &salt),
        "nidoo:$7$101$8ByG83gjOOd8TqHW$pYBnuy3hWyF7SI1EMLZE3/NTahEnAorkGhzthwFEyTulx8mn9VkqQdIM/2/6a0mrHH7T5QDY+SgGWTmJr899ZA=="
    );
}

#[test]
fn random_secret_is_24_url_safe_chars() {
    let a = random_secret();
    assert_eq!(a.len(), 24);
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_ne!(a, random_secret());
}

/// Whether `line` is the `passwd` line of `user` with `password`.
fn line_matches(line: &str, user: &str, password: &str) -> bool {
    let Some(salt) = line.split('$').nth(3) else {
        return false;
    };
    let salt: [u8; 12] = STANDARD.decode(salt).unwrap().try_into().unwrap();
    mosquitto_password_line(user, password, &salt) == line
}

/// A bundled install from before the app login: `bundled.json` without it, the hub's
/// line plus a hand-added Zigbee2MQTT line in `passwd`, the old `mosquitto.conf`.
fn old_install(dir: &Path) -> String {
    let salt = [7u8; 12];
    let hub_line = mosquitto_password_line("nidoo", "hubpass", &salt);
    let config = dir.join("mosquitto/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("passwd"),
        format!("{hub_line}\nzigbee2mqtt:$7$101$abc$def\n"),
    )
    .unwrap();
    std::fs::write(
        config.join("mosquitto.conf"),
        "listener 1883\npassword_file /mosquitto/config/passwd",
    )
    .unwrap();
    std::fs::write(
        dir.join(BUNDLED_FILE),
        r#"{"mqtt_user":"nidoo","mqtt_password":"hubpass","db_user":"nidoo","db_password":"dbpass","db_name":"nidoo"}"#,
    )
    .unwrap();
    hub_line
}

#[test]
fn fresh_install_writes_every_login() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Created);
    let b = load(dir).unwrap();
    let (user, password) = b.app_login().unwrap();
    assert_eq!(user, APP_MQTT_USER);
    assert_eq!(password.len(), 24);
    assert_ne!(password, b.mqtt_password);
    assert_eq!(
        b.logins.keys().map(String::as_str).collect::<Vec<_>>(),
        ["nidoo-frigate", "nidoo-sound", "nidoo-z2m"]
    );
    let passwd = read(dir, "mosquitto/config/passwd");
    let lines: Vec<&str> = passwd.lines().collect();
    assert_eq!(lines.len(), 5);
    assert!(line_matches(lines[0], "nidoo", &b.mqtt_password));
    assert!(line_matches(lines[1], APP_MQTT_USER, password));
    for (line, name) in lines[2..].iter().zip(CLIENT_LOGINS) {
        let secret = b.login(name).unwrap();
        assert_eq!(secret.len(), 24);
        assert!(line_matches(line, name, secret), "{name}");
    }
    assert_eq!(read(dir, "mosquitto/config/acl"), MOSQUITTO_ACL);
    let conf = read(dir, "mosquitto/config/mosquitto.conf");
    assert!(has_acl_file(&conf));
    assert!(has_log_topic(&conf));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("mosquitto/config/acl"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

/// The `user` lines of an ACL, in order.
fn users(acl: &str) -> Vec<String> {
    acl.lines()
        .filter_map(|l| l.trim().strip_prefix("user "))
        .map(|u| u.trim().to_owned())
        .collect()
}

/// The rule lines (no comment, no blank) of one login's section in the shipped ACL.
fn rules(name: &str) -> Vec<String> {
    acl_section(name)
        .unwrap()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_shipped_acl_has_one_section_per_login() {
    assert_eq!(
        users(MOSQUITTO_ACL),
        [
            "nidoo",
            "nidoo-app",
            "nidoo-z2m",
            "nidoo-sound",
            "nidoo-frigate"
        ]
    );
    assert!(
        !MOSQUITTO_ACL
            .lines()
            .any(|l| l.trim().starts_with("pattern"))
    );
    assert_eq!(
        rules("nidoo"),
        ["user nidoo", "topic readwrite #", "topic read $SYS/#"]
    );
    assert_eq!(
        rules(APP_MQTT_USER),
        [
            "user nidoo-app",
            "topic readwrite #",
            "topic deny nidoo/push/notification/#",
            "topic deny nidoo/alarm/settings",
            "topic deny nidoo/flow_labels",
            "topic deny nidoo/automation/#",
            "topic deny $SYS/#",
        ]
    );
    for name in ["nidoo-z2m", "nidoo-sound"] {
        let rules = rules(name);
        for deny in [
            "topic deny nidoo/push/#",
            "topic deny nidoo/automation/#",
            "topic deny nidoo/alarm/#",
            "topic deny nidoo/flow_labels",
        ] {
            assert!(rules.iter().any(|r| r == deny), "{name}: {deny}");
        }
        // A deny wins over the discovery grant, and a thermostat's discovery is
        // `nidoo/climate/<node>/<object>/config`: only the engine's documents are denied.
        for deny in [
            "topic deny nidoo/climate/house",
            "topic deny nidoo/climate/zone/#",
        ] {
            assert!(rules.iter().any(|r| r == deny), "{name}: {deny}");
        }
        assert!(
            !rules.iter().any(|r| r == "topic deny nidoo/climate/#"),
            "{name} could not publish a thermostat's discovery"
        );
    }
    // nidoo-sound's default discovery prefix is `homeassistant`.
    let sound = rules("nidoo-sound");
    for grant in [
        "topic read homeassistant/status",
        "topic write homeassistant/+/+/+/config",
        "topic read nidoo/status",
        "topic write nidoo/+/+/+/config",
    ] {
        assert!(sound.iter().any(|r| r == grant), "nidoo-sound: {grant}");
    }
    assert_eq!(
        rules("nidoo-frigate"),
        ["user nidoo-frigate", "topic readwrite frigate/#"]
    );
    assert!(acl_section("someone").is_none());
}

#[test]
fn the_205_acl_is_kept_byte_for_byte() {
    assert_eq!(users(MOSQUITTO_ACL_V1), ["nidoo-app"]);
    assert!(MOSQUITTO_ACL_V1.contains("pattern readwrite #"));
}

#[test]
fn upgrade_adds_the_app_login_and_keeps_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let hub_line = old_install(dir);
    assert_eq!(
        init_bundled(dir).unwrap(),
        InitOutcome::LoginsAdded { app: true }
    );
    let b = load(dir).unwrap();
    assert_eq!(b.mqtt_password, "hubpass");
    assert_eq!(b.db_password, "dbpass");
    let (user, password) = b.app_login().unwrap();
    let passwd = read(dir, "mosquitto/config/passwd");
    let lines: Vec<&str> = passwd.lines().collect();
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[0], hub_line);
    assert_eq!(lines[1], "zigbee2mqtt:$7$101$abc$def");
    assert!(line_matches(lines[2], user, password));
    for (line, name) in lines[3..].iter().zip(CLIENT_LOGINS) {
        assert!(line_matches(line, name, b.login(name).unwrap()), "{name}");
    }
    // No ACL yet and a login of the user's own: it keeps its full access through the
    // #205 file, its app section denied the flows, and the new logins get their sections.
    let acl = read(dir, "mosquitto/config/acl");
    assert!(acl.starts_with(&with_app_flows_denied(MOSQUITTO_ACL_V1).unwrap()));
    assert_eq!(
        users(&acl),
        ["nidoo-app", "nidoo-z2m", "nidoo-sound", "nidoo-frigate"]
    );
    let conf = read(dir, "mosquitto/config/mosquitto.conf");
    assert!(conf.starts_with("listener 1883\npassword_file /mosquitto/config/passwd\n"));
    assert!(has_acl_file(&conf));
    assert!(has_log_topic(&conf));
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Kept);
    assert_eq!(read(dir, "mosquitto/config/passwd"), passwd);
    assert_eq!(read(dir, "mosquitto/config/mosquitto.conf"), conf);
    assert_eq!(read(dir, "mosquitto/config/acl"), acl);
}

/// A bundled install as #205 left it: the app login, the #205 ACL and `mosquitto.conf`.
fn install_205(dir: &Path) -> String {
    let salt = [7u8; 12];
    let passwd = format!(
        "{}\n{}\n",
        mosquitto_password_line("nidoo", "hubpass", &salt),
        mosquitto_password_line(APP_MQTT_USER, "apppass", &salt)
    );
    let config = dir.join("mosquitto/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("passwd"), &passwd).unwrap();
    std::fs::write(config.join("acl"), MOSQUITTO_ACL_V1).unwrap();
    std::fs::write(
        config.join("mosquitto.conf"),
        "log_dest stdout\nlistener 1883\npassword_file /mosquitto/config/passwd\nacl_file /mosquitto/config/acl\n",
    )
    .unwrap();
    std::fs::write(
        dir.join(BUNDLED_FILE),
        r#"{"mqtt_user":"nidoo","mqtt_password":"hubpass","db_user":"nidoo","db_password":"dbpass","db_name":"nidoo","app_mqtt_user":"nidoo-app","app_mqtt_password":"apppass"}"#,
    )
    .unwrap();
    passwd
}

#[test]
fn upgrade_from_205_replaces_unmodified_acl() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let old = install_205(dir);
    assert_eq!(
        init_bundled(dir).unwrap(),
        InitOutcome::LoginsAdded { app: false }
    );
    let b = load(dir).unwrap();
    assert_eq!(b.app_login(), Some((APP_MQTT_USER, "apppass")));
    let passwd = read(dir, "mosquitto/config/passwd");
    assert!(passwd.starts_with(&old));
    let new: Vec<&str> = passwd[old.len()..].lines().collect();
    assert_eq!(new.len(), 3);
    for (line, name) in new.iter().zip(CLIENT_LOGINS) {
        assert!(line_matches(line, name, b.login(name).unwrap()), "{name}");
    }
    assert_eq!(read(dir, "mosquitto/config/acl"), MOSQUITTO_ACL);
    let conf = read(dir, "mosquitto/config/mosquitto.conf");
    assert_eq!(conf.matches("log_dest topic").count(), 1);
    assert_eq!(conf.matches("acl_file").count(), 1);
}

#[test]
fn unknown_login_blocks_acl_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let old = install_205(dir);
    std::fs::write(
        dir.join("mosquitto/config/passwd"),
        format!("{old}heater:$7$101$abc$def\n"),
    )
    .unwrap();
    init_bundled(dir).unwrap();
    let acl = read(dir, "mosquitto/config/acl");
    assert!(acl.starts_with(&with_app_flows_denied(MOSQUITTO_ACL_V1).unwrap()));
    assert_eq!(
        users(&acl),
        ["nidoo-app", "nidoo-z2m", "nidoo-sound", "nidoo-frigate"]
    );
    assert!(acl.ends_with('\n'));
    assert!(read(dir, "mosquitto/config/passwd").contains("\nheater:$7$101$abc$def\n"));
}

/// A bundled install with every login and the ACL shipped before the app's flows deny.
fn install_before_flows_deny(dir: &Path) -> String {
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Created);
    let mut b = load(dir).unwrap();
    b.app_flows_denied = false;
    write_bundled(dir, &b).unwrap();
    // The app's section comes first: its line is the first one.
    let old = MOSQUITTO_ACL.replacen(&format!("{APP_FLOWS_DENY}\n"), "", 1);
    assert_eq!(old.matches(APP_FLOWS_DENY).count(), 2);
    std::fs::write(dir.join("mosquitto/config/acl"), &old).unwrap();
    old
}

#[test]
fn upgrade_denies_the_app_the_flows_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    install_before_flows_deny(dir);
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::AclUpdated);
    assert_eq!(read(dir, "mosquitto/config/acl"), MOSQUITTO_ACL);
    assert!(load(dir).unwrap().app_flows_denied);
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Kept);
    // A user who takes the line out again keeps it out.
    let mine = MOSQUITTO_ACL.replacen(&format!("{APP_FLOWS_DENY}\n"), "", 1);
    std::fs::write(dir.join("mosquitto/config/acl"), &mine).unwrap();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Kept);
    assert_eq!(read(dir, "mosquitto/config/acl"), mine);
}

#[test]
fn upgrade_with_the_deny_already_there_only_marks_it_done() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    install_before_flows_deny(dir);
    std::fs::write(dir.join("mosquitto/config/acl"), MOSQUITTO_ACL).unwrap();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Kept);
    assert_eq!(read(dir, "mosquitto/config/acl"), MOSQUITTO_ACL);
    assert!(load(dir).unwrap().app_flows_denied);
}

#[test]
fn flows_deny_goes_into_the_app_section_only() {
    // No flow-label deny: after the section's last topic line, before the next user.
    assert_eq!(
        with_app_flows_denied(
            "user nidoo\ntopic readwrite #\n\nuser nidoo-app\n# mine\ntopic readwrite #\ntopic deny a\n\nuser x\ntopic readwrite b"
        )
        .unwrap(),
        format!(
            "user nidoo\ntopic readwrite #\n\nuser nidoo-app\n# mine\ntopic readwrite #\ntopic deny a\n{APP_FLOWS_DENY}\n\nuser x\ntopic readwrite b"
        )
    );
    // The last line, without a newline.
    assert_eq!(
        with_app_flows_denied("user nidoo-app\ntopic readwrite #").unwrap(),
        format!("user nidoo-app\ntopic readwrite #\n{APP_FLOWS_DENY}\n")
    );
    // No topic line: right after the user line.
    assert_eq!(
        with_app_flows_denied("user nidoo-app\n").unwrap(),
        format!("user nidoo-app\n{APP_FLOWS_DENY}\n")
    );
    // No app section, a commented one, or the line already there (spaced differently).
    assert!(with_app_flows_denied("user nidoo\ntopic readwrite #\n").is_none());
    assert!(with_app_flows_denied("# user nidoo-app\ntopic readwrite #\n").is_none());
    assert!(with_app_flows_denied("user nidoo-app\n  topic  deny nidoo/automation/#\n").is_none());
    // Another login's deny does not count for the app.
    assert!(
        with_app_flows_denied(&format!(
            "user nidoo-z2m\n{APP_FLOWS_DENY}\nuser nidoo-app\n"
        ))
        .is_some()
    );
}

#[test]
fn upgrade_keeps_an_existing_user_section() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    install_205(dir);
    let mine = "user nidoo-z2m\ntopic readwrite zigbee2mqtt/#";
    std::fs::write(dir.join("mosquitto/config/acl"), mine).unwrap();
    init_bundled(dir).unwrap();
    let acl = read(dir, "mosquitto/config/acl");
    assert!(acl.starts_with(&format!("{mine}\n\nuser nidoo-sound\n")));
    assert_eq!(users(&acl), ["nidoo-z2m", "nidoo-sound", "nidoo-frigate"]);
}

#[test]
fn upgrade_appends_log_dest_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    install_205(dir);
    let conf = "log_dest topic\nacl_file /mosquitto/config/acl\n";
    std::fs::write(dir.join("mosquitto/config/mosquitto.conf"), conf).unwrap();
    init_bundled(dir).unwrap();
    assert_eq!(read(dir, "mosquitto/config/mosquitto.conf"), conf);
}

#[test]
fn second_upgrade_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    install_205(dir);
    init_bundled(dir).unwrap();
    let files = [
        BUNDLED_FILE,
        "mosquitto/config/passwd",
        "mosquitto/config/acl",
        "mosquitto/config/mosquitto.conf",
    ];
    let before: Vec<String> = files.iter().map(|f| read(dir, f)).collect();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Kept);
    let after: Vec<String> = files.iter().map(|f| read(dir, f)).collect();
    assert_eq!(before, after);
}

#[test]
fn upgrade_keeps_an_own_acl_and_acl_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    old_install(dir);
    let conf = "listener 1883\nacl_file /mosquitto/config/mine\n";
    std::fs::write(dir.join("mosquitto/config/mosquitto.conf"), conf).unwrap();
    std::fs::write(dir.join("mosquitto/config/acl"), "# mine").unwrap();
    assert_eq!(
        init_bundled(dir).unwrap(),
        InitOutcome::LoginsAdded { app: true }
    );
    assert_eq!(
        read(dir, "mosquitto/config/mosquitto.conf"),
        format!("{conf}log_dest topic\n")
    );
    let acl = read(dir, "mosquitto/config/acl");
    assert!(acl.starts_with("# mine\n\nuser nidoo-app\n"));
    assert_eq!(
        users(&acl),
        ["nidoo-app", "nidoo-z2m", "nidoo-sound", "nidoo-frigate"]
    );
}

#[test]
fn replace_passwd_line_keeps_others() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let old = install_205(dir);
    std::fs::write(passwd_path(dir), format!("{old}heater:$7$101$abc$def\n")).unwrap();
    replace_passwd_line(dir, "nidoo", "fresh").unwrap();
    let passwd = read(dir, "mosquitto/config/passwd");
    let lines: Vec<&str> = passwd.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], old.lines().nth(1).unwrap());
    assert_eq!(lines[1], "heater:$7$101$abc$def");
    assert!(line_matches(lines[2], "nidoo", "fresh"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(passwd_path(dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn upgrade_replaces_an_app_line_left_by_a_partial_run() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    old_install(dir);
    let path = dir.join("mosquitto/config/passwd");
    let mut passwd = std::fs::read_to_string(&path).unwrap();
    passwd.push_str("nidoo-app:stale\n");
    std::fs::write(&path, passwd).unwrap();
    assert_eq!(
        init_bundled(dir).unwrap(),
        InitOutcome::LoginsAdded { app: true }
    );
    let b = load(dir).unwrap();
    let (user, password) = b.app_login().unwrap();
    let passwd = read(dir, "mosquitto/config/passwd");
    let app: Vec<&str> = passwd
        .lines()
        .filter(|l| l.starts_with("nidoo-app:"))
        .collect();
    assert_eq!(app.len(), 1);
    assert!(line_matches(app[0], user, password));
}

#[test]
fn acl_file_directive_is_found_only_uncommented() {
    assert!(has_acl_file("a\n  acl_file /x\n"));
    assert!(!has_acl_file("# acl_file /x\nacl_filex /y\n"));
    assert!(!has_acl_file(""));
}

#[test]
fn debug_masks_the_app_password() {
    let tmp = tempfile::tempdir().unwrap();
    init_bundled(tmp.path()).unwrap();
    let b = load(tmp.path()).unwrap();
    let (_, password) = b.app_login().unwrap();
    let debug = format!("{b:?}");
    assert!(!debug.contains(password));
    for name in CLIENT_LOGINS {
        assert!(!debug.contains(b.login(name).unwrap()), "{name}");
    }
    let pending = Bundled {
        pending_mqtt_password: Some("pendingsecret".into()),
        ..b
    };
    assert!(!format!("{pending:?}").contains("pendingsecret"));
}

#[test]
fn creates_everything_in_an_empty_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Created);
    let b = load(dir).unwrap();
    assert_eq!(b.mqtt_user, "nidoo");
    assert_eq!(b.db_user, "nidoo");
    assert_eq!(b.db_name, "nidoo");
    assert_eq!(read(dir, "bundled/db-password"), b.db_password);
    let passwd = read(dir, "mosquitto/config/passwd");
    let line = passwd.lines().next().unwrap();
    assert!(line.starts_with("nidoo:$7$101$"));
    let salt: [u8; 12] = STANDARD
        .decode(line.split('$').nth(3).unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        mosquitto_password_line("nidoo", &b.mqtt_password, &salt),
        line
    );
    assert!(read(dir, "mosquitto/config/mosquitto.conf").contains("allow_anonymous false"));
    assert!(dir.join("mosquitto/data").is_dir());
    assert!(dir.join("mosquitto/log").is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for rel in [
            BUNDLED_FILE,
            "bundled/db-password",
            "mosquitto/config/passwd",
        ] {
            let mode = std::fs::metadata(dir.join(rel))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{rel}");
        }
    }
}

#[test]
fn second_run_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(init_bundled(tmp.path()).unwrap(), InitOutcome::Created);
    let before = std::fs::read(tmp.path().join(BUNDLED_FILE)).unwrap();
    assert_eq!(init_bundled(tmp.path()).unwrap(), InitOutcome::Kept);
    assert_eq!(
        std::fs::read(tmp.path().join(BUNDLED_FILE)).unwrap(),
        before
    );
}

#[test]
fn init_skips_a_configured_hub() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(HUB_FILE), "").unwrap();
    assert_eq!(
        init_bundled(tmp.path()).unwrap(),
        InitOutcome::HubConfigured
    );
    assert!(!tmp.path().join(BUNDLED_FILE).exists());
    assert!(!tmp.path().join("mosquitto").exists());
}

#[test]
fn refuses_when_the_database_exists_without_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("timescaledb")).unwrap();
    std::fs::write(tmp.path().join("timescaledb/PG_VERSION"), "16\n").unwrap();
    assert_eq!(
        init_bundled(tmp.path()).unwrap(),
        InitOutcome::DatabaseWithoutCredentials
    );
    assert!(!tmp.path().join(BUNDLED_FILE).exists());
}

#[test]
fn regenerates_after_a_partial_run() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("mosquitto/config")).unwrap();
    std::fs::write(dir.join("mosquitto/config/passwd"), "stale").unwrap();
    std::fs::create_dir_all(dir.join("bundled")).unwrap();
    std::fs::write(dir.join("bundled/db-password"), "stale").unwrap();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Created);
    let b = load(dir).unwrap();
    assert_eq!(read(dir, "bundled/db-password"), b.db_password);
    let passwd = read(dir, "mosquitto/config/passwd");
    assert!(line_matches(
        passwd.lines().next().unwrap(),
        "nidoo",
        &b.mqtt_password
    ));
}

#[test]
fn keeps_an_edited_mosquitto_conf() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("mosquitto/config")).unwrap();
    std::fs::write(dir.join("mosquitto/config/mosquitto.conf"), "# mine").unwrap();
    assert_eq!(init_bundled(dir).unwrap(), InitOutcome::Created);
    assert_eq!(read(dir, "mosquitto/config/mosquitto.conf"), "# mine");
}
