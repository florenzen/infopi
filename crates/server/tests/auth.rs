// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

mod admin;

use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::Duration;

use admin::{Admin, Browser, PASSWORD, expect_error, json};
use infokiosk_protocol::admin::{
    ErrorCode, NewUser, PasswordChange, SessionInfo, UserSummary, paths,
};
use infokiosk_server::admin_app::Options;
use infokiosk_server::auth::{FAILED_LOGIN_WINDOW, MAX_FAILED_LOGINS};
use infokiosk_server::users::verify_password;
use reqwest::StatusCode;

const DAY: Duration = Duration::from_secs(24 * 3600);
const NEW_PASSWORD: &str = "a new and better one";

fn change(current: &str, new: &str) -> PasswordChange {
    PasswordChange {
        current: current.to_owned(),
        new: new.to_owned(),
    }
}

#[tokio::test]
async fn login_and_logout() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut browser = admin.browser();

    assert_eq!(browser.session().await, None);
    for (user, password) in [("anna", "wrong password"), ("nobody", PASSWORD)] {
        expect_error(
            browser.login(user, password).await,
            StatusCode::UNAUTHORIZED,
            ErrorCode::WrongCredentials,
        )
        .await;
        assert_eq!(browser.cookie, None);
    }

    let response = browser.login("anna", PASSWORD).await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    for attribute in [
        "Path=/",
        "Max-Age=2592000",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
    ] {
        assert!(cookie.contains(attribute), "{cookie}");
    }
    let info: SessionInfo = json(response).await;
    assert_eq!(info.username, "anna");
    assert!(!info.must_change);

    let info = browser.session().await.unwrap();
    assert_eq!(info.username, "anna");
    assert_eq!(browser.get(paths::INFO).await.status(), StatusCode::OK);
    assert_eq!(browser.get(paths::USERS).await.status(), StatusCode::OK);

    let response = browser.post(paths::LOGOUT, ()).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(browser.cookie, None);
    assert_eq!(admin.session_files(), 0);
    expect_error(
        browser.get(paths::INFO).await,
        StatusCode::UNAUTHORIZED,
        ErrorCode::Unauthorized,
    )
    .await;
}

#[tokio::test]
async fn every_api_route_but_login_needs_a_session() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut browser = admin.browser();
    for (method, path) in [
        ("GET", paths::INFO),
        ("GET", paths::USERS),
        ("POST", paths::USERS),
        ("POST", paths::LOGOUT),
        ("POST", paths::PASSWORD),
        ("DELETE", &paths::user("anna")),
    ] {
        let response = browser
            .request(method.parse().unwrap(), path, Some(serde_json::json!({})))
            .await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
    assert_eq!(browser.session().await, None);
    // a made-up session ID neither
    browser.cookie = Some(format!("infokiosk-session={}", "ab".repeat(32)));
    assert_eq!(
        browser.get(paths::INFO).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(browser.session().await, None);
    assert_eq!(admin.users().load().unwrap().users.len(), 1);
}

#[tokio::test]
async fn sessions_survive_a_restart() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let browser = admin.browser().logged_in("anna").await;
    let files = fs::read_dir(admin.dir.path().join("sessions")).unwrap();
    for file in files {
        let mode = file.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let mut restarted = browser.to(admin.restart().await);
    let info = restarted.session().await.unwrap();
    assert_eq!(info.username, "anna");
}

#[tokio::test]
async fn a_new_password_must_be_set_before_anything_else() {
    let admin = Admin::start().await;
    admin.add_user("anna", true);
    let mut browser = admin.browser();

    let info: SessionInfo = json(browser.login("anna", PASSWORD).await).await;
    assert!(info.must_change);
    for path in [paths::INFO, paths::USERS] {
        expect_error(
            browser.get(path).await,
            StatusCode::FORBIDDEN,
            ErrorCode::PasswordChangeRequired,
        )
        .await;
    }
    let info = browser.session().await.unwrap();
    assert!(info.must_change);

    for (change, field, code) in [
        (
            change("wrong password", NEW_PASSWORD),
            "current",
            ErrorCode::WrongPassword,
        ),
        (
            change(PASSWORD, "short"),
            "new",
            ErrorCode::PasswordTooShort,
        ),
        (
            change(PASSWORD, PASSWORD),
            "new",
            ErrorCode::PasswordUnchanged,
        ),
        (
            change(PASSWORD, &"x".repeat(257)),
            "new",
            ErrorCode::PasswordTooLong,
        ),
    ] {
        let error = expect_error(
            browser.post(paths::PASSWORD, change).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Invalid,
        )
        .await;
        assert_eq!(error.fields.len(), 1);
        assert_eq!(error.fields[0].field, field);
        assert_eq!(error.fields[0].code, code);
    }

    let response = browser
        .post(paths::PASSWORD, change(PASSWORD, NEW_PASSWORD))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let info: SessionInfo = json(response).await;
    assert!(!info.must_change);
    assert_eq!(browser.get(paths::USERS).await.status(), StatusCode::OK);

    let mut other = admin.browser();
    expect_error(
        other.login("anna", PASSWORD).await,
        StatusCode::UNAUTHORIZED,
        ErrorCode::WrongCredentials,
    )
    .await;
    assert_eq!(
        other.login("anna", NEW_PASSWORD).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_new_password_ends_the_other_sessions() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut phone = admin.browser().logged_in("anna").await;
    let mut laptop = admin.browser().logged_in("anna").await;

    let response = phone
        .post(paths::PASSWORD, change(PASSWORD, NEW_PASSWORD))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(phone.session().await.is_some());
    assert_eq!(laptop.session().await, None);
    assert_eq!(laptop.cookie, None);

    // a reset from the CLI ends all of them
    admin
        .users()
        .set_password("anna", "reset by the cli", true)
        .unwrap();
    assert_eq!(phone.session().await, None);
    assert_eq!(admin.session_files(), 0);
}

#[tokio::test]
async fn changing_requests_from_other_origins_are_refused() {
    let options = Options {
        allowed_origins: vec!["http://localhost:8080".to_owned()],
        ..Options::default()
    };
    let admin = Admin::start_with(options, admin::no_assets()).await;
    admin.add_user("anna", false);
    admin.add_user("bert", false);
    let mut browser = admin.browser().logged_in("anna").await;

    for origin in [
        Some("https://evil.example"),
        Some(&format!("http://{}", admin.addr)),
        Some("null"),
        None,
    ] {
        browser.origin = origin.map(str::to_owned);
        expect_error(
            browser.delete(&paths::user("bert")).await,
            StatusCode::FORBIDDEN,
            ErrorCode::ForbiddenOrigin,
        )
        .await;
        expect_error(
            browser.login("anna", PASSWORD).await,
            StatusCode::FORBIDDEN,
            ErrorCode::ForbiddenOrigin,
        )
        .await;
        // reading needs no Origin
        assert_eq!(browser.get(paths::USERS).await.status(), StatusCode::OK);
    }
    assert_eq!(admin.users().load().unwrap().users.len(), 2);

    browser.origin = Some("http://localhost:8080".to_owned());
    assert_eq!(
        browser.delete(&paths::user("bert")).await.status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn failed_logins_are_limited_per_client() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut browser = admin.browser();

    for _ in 0..MAX_FAILED_LOGINS {
        expect_error(
            browser.login("anna", "guess").await,
            StatusCode::UNAUTHORIZED,
            ErrorCode::WrongCredentials,
        )
        .await;
    }
    // even the right password, until the window has passed
    let response = browser.login("anna", PASSWORD).await;
    assert_eq!(
        response.headers()["retry-after"],
        &FAILED_LOGIN_WINDOW.as_secs().to_string()
    );
    let error = expect_error(
        response,
        StatusCode::TOO_MANY_REQUESTS,
        ErrorCode::RateLimited,
    )
    .await;
    assert_eq!(
        error.retry_after_seconds,
        Some(FAILED_LOGIN_WINDOW.as_secs())
    );

    let other_client = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
    let mut other = Browser::from(admin.addr, Some(other_client));
    assert_eq!(other.login("anna", PASSWORD).await.status(), StatusCode::OK);

    admin
        .clock
        .advance(FAILED_LOGIN_WINDOW - Duration::from_secs(60));
    let response = browser.login("anna", PASSWORD).await;
    assert_eq!(response.headers()["retry-after"], "60");
    admin.clock.advance(Duration::from_secs(60));
    assert_eq!(
        browser.login("anna", PASSWORD).await.status(),
        StatusCode::OK
    );

    // a successful login starts the count again
    for _ in 0..MAX_FAILED_LOGINS - 1 {
        browser.login("anna", "guess").await;
    }
    assert_eq!(
        browser.login("anna", PASSWORD).await.status(),
        StatusCode::OK
    );
    for _ in 0..MAX_FAILED_LOGINS - 1 {
        browser.login("anna", "guess").await;
    }
    assert_eq!(
        browser.login("anna", PASSWORD).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn unused_sessions_expire_after_30_days() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut used = admin.browser().logged_in("anna").await;
    let mut almost = admin.browser().logged_in("anna").await;
    let mut unused = admin.browser().logged_in("anna").await;

    admin.clock.advance(20 * DAY);
    assert!(used.session().await.is_some());

    admin.clock.advance(10 * DAY - Duration::from_secs(1));
    assert!(almost.session().await.is_some());
    admin.clock.advance(Duration::from_secs(1));
    assert_eq!(unused.session().await, None);
    assert_eq!(unused.cookie, None);
    // renewed at day 20
    assert!(used.session().await.is_some());

    admin.clock.advance(30 * DAY);
    assert_eq!(used.session().await, None);
}

#[tokio::test]
async fn sessions_in_use_are_renewed_once_a_day() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut browser = admin.browser().logged_in("anna").await;

    let response = browser.get(paths::SESSION).await;
    assert!(!response.headers().contains_key("set-cookie"));

    admin.clock.advance(DAY + Duration::from_secs(1));
    let response = browser.get(paths::SESSION).await;
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("Max-Age=2592000"), "{cookie}");
}

#[tokio::test]
async fn expired_sessions_are_removed_at_startup() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    admin.browser().logged_in("anna").await;
    let _kept = admin.browser().logged_in("anna").await;
    fs::write(admin.dir.path().join("sessions/.leftover.tmp"), "").unwrap();
    assert_eq!(admin.session_files(), 3);

    admin.clock.advance(31 * DAY);
    admin.restart().await;
    assert_eq!(admin.session_files(), 0);
}

#[tokio::test]
async fn users_can_be_listed_added_and_removed() {
    let admin = Admin::start().await;
    admin.add_user("anna", false);
    let mut browser = admin.browser().logged_in("anna").await;

    let new = |name: &str, password: &str| NewUser {
        name: name.to_owned(),
        password: password.to_owned(),
    };
    let response = browser.post(paths::USERS, new("bert", PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let users: Vec<UserSummary> = json(browser.get(paths::USERS).await).await;
    assert_eq!(
        users,
        [
            UserSummary {
                name: "anna".to_owned(),
                must_change: false
            },
            UserSummary {
                name: "bert".to_owned(),
                must_change: true
            },
        ]
    );
    let hash = &admin.users().get("bert").unwrap().unwrap().password_hash;
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    let mode = fs::metadata(admin.dir.path().join("users.toml"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    for (user, field, code) in [
        (new("bert", PASSWORD), "name", ErrorCode::UserExists),
        (new("Bert", PASSWORD), "name", ErrorCode::InvalidUserName),
        (new("", PASSWORD), "name", ErrorCode::InvalidUserName),
        (
            new("carla", "short"),
            "password",
            ErrorCode::PasswordTooShort,
        ),
        (
            new("carla-1234", "CARLA-1234"),
            "password",
            ErrorCode::PasswordIsName,
        ),
    ] {
        let error = expect_error(
            browser.post(paths::USERS, user).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Invalid,
        )
        .await;
        assert_eq!(error.fields[0].field, field);
        assert_eq!(error.fields[0].code, code);
    }

    let mut bert = admin.browser().logged_in("bert").await;
    assert_eq!(
        browser.delete(&paths::user("bert")).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(bert.session().await, None);
    expect_error(
        browser.delete(&paths::user("bert")).await,
        StatusCode::NOT_FOUND,
        ErrorCode::NoSuchUser,
    )
    .await;
    expect_error(
        browser.delete(&paths::user("anna")).await,
        StatusCode::CONFLICT,
        ErrorCode::LastUser,
    )
    .await;
}

#[test]
fn hashes_verify_only_the_right_password() {
    let dir = tempfile::tempdir().unwrap();
    let users = infokiosk_server::users::UserStore::new(dir.path());
    users.add("anna", PASSWORD, false).unwrap();
    let anna = users.get("anna").unwrap().unwrap();
    assert!(verify_password(Some(&anna), PASSWORD));
    assert!(!verify_password(Some(&anna), NEW_PASSWORD));
    assert!(!verify_password(None, PASSWORD));
}

fn cli(data_dir: &std::path::Path, args: &[&str], stdin: &str) -> (bool, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_infokiosk-server"))
        .arg("user")
        .arg("--data-dir")
        .arg(data_dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), text)
}

#[test]
fn the_cli_manages_users() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let users = infokiosk_server::users::UserStore::new(path);

    let (ok, _) = cli(
        path,
        &["add", "admin", "--password-stdin", "--must-change"],
        &format!("{PASSWORD}\n"),
    );
    assert!(ok);
    let admin = users.get("admin").unwrap().unwrap();
    assert!(admin.must_change);
    assert!(verify_password(Some(&admin), PASSWORD));

    let (ok, output) = cli(path, &["add", "anna", "--password-stdin"], "short\n");
    assert!(!ok);
    assert!(output.contains("too short"), "{output}");

    let (ok, output) = cli(path, &["add", "anna"], "");
    assert!(ok);
    let password = output
        .split("password: ")
        .nth(1)
        .and_then(|rest| rest.lines().next())
        .unwrap();
    assert_eq!(password.len(), 19, "{output}");
    let anna = users.get("anna").unwrap().unwrap();
    assert!(anna.must_change);
    assert!(verify_password(Some(&anna), password));

    let (ok, output) = cli(path, &["list"], "");
    assert!(ok);
    assert_eq!(
        output,
        "admin  (must change password)\nanna  (must change password)\n"
    );

    let (ok, output) = cli(path, &["reset", "admin"], "");
    assert!(ok);
    let password = output.split(": ").nth(1).unwrap().lines().next().unwrap();
    let admin = users.get("admin").unwrap().unwrap();
    assert!(verify_password(Some(&admin), password));
    assert!(!verify_password(Some(&admin), PASSWORD));

    assert!(cli(path, &["remove", "anna"], "").0);
    let (ok, output) = cli(path, &["remove", "admin"], "");
    assert!(!ok);
    assert!(output.contains("last user"), "{output}");
    let (ok, output) = cli(path, &["reset", "nobody"], "");
    assert!(!ok);
    assert!(output.contains("no such user"), "{output}");
}
