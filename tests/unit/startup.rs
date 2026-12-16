use super::*;
use std::time::Duration;

#[test]
fn parses_nogui_and_auth_flags_and_rejects_invalid_arguments() {
    let args = |values: &[&str]| {
        values
            .iter()
            .map(|value| (*value).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(parse_args(args(&[])).unwrap(), Options::default());
    assert_eq!(
        parse_args(args(&["--nogui"])).unwrap(),
        Options {
            no_gui: true,
            check_auth: false
        }
    );
    assert_eq!(
        parse_args(args(&["--check-auth"])).unwrap(),
        Options {
            no_gui: false,
            check_auth: true
        }
    );
    for flags in [["--nogui", "--check-auth"], ["--check-auth", "--nogui"]] {
        assert_eq!(
            parse_args(args(&flags)).unwrap(),
            Options {
                no_gui: true,
                check_auth: true
            }
        );
    }
    assert!(parse_args(args(&["--unknown"])).is_err());
    assert!(parse_args(args(&["--nogui", "--nogui"])).is_err());
}

#[test]
fn nogui_starts_worker_without_opening_a_window() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for missing in [vec![], vec!["missing".to_owned()]] {
        let (started, result) = std::sync::mpsc::channel();
        launch(
            &runtime,
            &missing,
            true,
            move |gui| async move {
                started.send(gui.is_none()).unwrap();
                Ok(())
            },
            |_, _, _| panic!("the window must not be opened"),
        )
        .unwrap();
        assert!(result.recv_timeout(Duration::from_secs(2)).unwrap());
    }
    let error = launch(
        &runtime,
        &[],
        true,
        |_| async { anyhow::bail!("worker failed") },
        |_, _, _| panic!("the window must not be opened"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("worker failed"));
}

#[test]
fn missing_username_starts_worker_without_opening_a_window() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (started, result) = std::sync::mpsc::channel();
    launch(
        &runtime,
        &["missing".to_owned()],
        false,
        move |gui| async move {
            started.send(gui.is_none()).unwrap();
            Ok(())
        },
        |_, _, _| panic!("the window must not be opened"),
    )
    .unwrap();
    assert!(result.recv_timeout(Duration::from_secs(2)).unwrap());
}

#[test]
fn valid_usernames_open_a_window_and_start_the_worker() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (started, result) = std::sync::mpsc::channel();
    launch(
        &runtime,
        &[],
        false,
        move |gui| async move {
            started.send(gui.is_some()).unwrap();
            Ok(())
        },
        |_, _, _| {
            assert!(result.recv_timeout(Duration::from_secs(2)).unwrap());
            Ok(())
        },
    )
    .unwrap();
}

#[tokio::test]
async fn no_resolved_channels_stays_running_without_a_window() {
    let prepared = Prepared {
        http: reqwest::Client::new(),
        auth: auth::Auth::new("client".into(), "token".into(), None, None, "unused".into())
            .unwrap(),
        client_id: "client".into(),
        user_id: "user".into(),
        resolved: config::ResolvedSubscriptions {
            subscriptions: Vec::new(),
            missing_usernames: vec!["missing".into()],
        },
        show_keepalive: false,
        ignored_users: Vec::new(),
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(50), run(prepared, None))
            .await
            .is_err()
    );
}
