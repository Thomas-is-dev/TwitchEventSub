use super::*;
use crate::parse_show_keepalive;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;

fn welcome(id: &str) -> Message {
    Message::Text(
        json!({
            "metadata": {"message_type": "session_welcome"},
            "payload": {"session": {"id": id, "keepalive_timeout_seconds": 10}}
        })
        .to_string()
        .into(),
    )
}

#[tokio::test]
async fn ping_before_welcome_is_answered() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(Message::Ping(vec![1, 2].into())).await.unwrap();
        assert_eq!(
            socket.next().await.unwrap().unwrap(),
            Message::Pong(vec![1, 2].into())
        );
        socket.send(welcome("first")).await.unwrap();
    });
    let (_socket, session) = tokio::time::timeout(Duration::from_secs(3), connect_session(&url))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.id, "first");
    server.await.unwrap();
}

#[tokio::test]
async fn close_before_welcome_reports_the_close_frame() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.close(None).await.unwrap();
    });
    let error = match connect_session(&url).await {
        Ok(_) => panic!("expected an error"),
        Err(error) => error,
    };
    assert!(
        error
            .to_string()
            .contains("WebSocket closed before welcome")
    );
    server.await.unwrap();
}

#[test]
fn welcome_and_retry_policy_are_validated() {
    let json = json!({
        "metadata": {"message_type": "session_welcome"},
        "payload": {"session": {"id": "session", "keepalive_timeout_seconds": 10}}
    });
    assert_eq!(
        parse_welcome(&json).unwrap().keepalive,
        Duration::from_secs(13)
    );
    assert!(parse_welcome(&json!({"metadata": {"message_type": "session_keepalive"}})).is_err());
    let mut bad = json;
    bad["payload"]["session"]["keepalive_timeout_seconds"] = json!(0);
    assert!(parse_welcome(&bad).is_err());
    assert_eq!(next_retry(Duration::from_secs(1)), Duration::from_secs(2));
    assert_eq!(next_retry(Duration::from_secs(60)), Duration::from_secs(60));
}

#[test]
fn reconnect_urls_are_limited_to_twitch_wss() {
    assert!(validate_reconnect_url("wss://eventsub.wss.twitch.tv/ws").is_ok());
    for url in [
        "ws://eventsub.wss.twitch.tv/ws",
        "https://eventsub.wss.twitch.tv/ws",
        "wss://example.com/ws",
        "wss://eventsub.wss.twitch.tv.example.com/ws",
        "wss://user@eventsub.wss.twitch.tv/ws",
    ] {
        assert!(validate_reconnect_url(url).is_err(), "accepted {url}");
    }
}

#[test]
fn revocation_updates_only_matching_subscription() {
    let subscription = |id: &str| config::Subscription {
        username: id.into(),
        event_type: "stream.online".into(),
        version: "1".into(),
        condition: json!({"broadcaster_user_id": id}),
    };
    let wanted = [subscription("1"), subscription("2")];
    let mut states = [SubscriptionState::Active, SubscriptionState::Active];
    mark_revoked(
        &wanted,
        &mut states,
        &json!({
            "type": "stream.online",
            "version": "1",
            "condition": {"broadcaster_user_id": "1"}
        }),
    );
    assert!(matches!(states[0], SubscriptionState::Revoked));
    assert!(matches!(states[1], SubscriptionState::Active));
}

#[tokio::test]
async fn responds_to_ping_while_subscription_request_is_pending() {
    let websocket_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let websocket_url = format!("ws://{}", websocket_listener.local_addr().unwrap());
    let api_url = format!("http://{}", api_listener.local_addr().unwrap());
    let (request_started, request_seen) = tokio::sync::oneshot::channel();
    let (release_response, response_ready) = tokio::sync::oneshot::channel();
    let api = tokio::spawn(async move {
        let (mut stream, _) = api_listener.accept().await.unwrap();
        let mut request = [0; 8192];
        assert!(stream.read(&mut request).await.unwrap() > 0);
        request_started.send(()).unwrap();
        response_ready.await.unwrap();
        stream
            .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let server = tokio::spawn(async move {
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(welcome("first")).await.unwrap();
        request_seen.await.unwrap();
        socket.send(Message::Ping(vec![1].into())).await.unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Pong(_)))));
        release_response.send(()).unwrap();
    });
    let client = tokio::spawn(async move {
        let mut auth = auth::Auth::new(
            "client".into(),
            "test-token".into(),
            None,
            None,
            "unused".into(),
        )
        .unwrap();
        let wanted = [config::Subscription {
            username: "example".into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "1"}),
        }];
        eventsub_loop(
            &reqwest::Client::new(),
            &mut auth,
            EventSubConfig {
                client_id: "client",
                user_id: "user",
                wanted: &wanted,
                ignored_users: &[],
                show_keepalive: false,
                eventsub_url: &websocket_url,
                api_url: &api_url,
                streams_url: None,
            },
            None,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    api.await.unwrap();
    client.abort();
}

#[tokio::test]
async fn retries_only_failed_subscription_without_dropping_active_session() {
    let websocket_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let websocket_url = format!("ws://{}", websocket_listener.local_addr().unwrap());
    let api_url = format!("http://{}", api_listener.local_addr().unwrap());
    let (retry_finished, mut retry_seen) = tokio::sync::oneshot::channel();
    let api = tokio::spawn(async move {
        for (status, username) in [
            ("202 Accepted", "alice"),
            ("503 Service Unavailable", "bob"),
            ("202 Accepted", "bob"),
        ] {
            let (mut stream, _) = api_listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 8192];
            loop {
                let count = stream.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                request.extend_from_slice(&buffer[..count]);
                if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length: usize = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    if request.len() >= end + 4 + length {
                        assert!(String::from_utf8_lossy(&request[end + 4..]).contains(username));
                        break;
                    }
                }
            }
            stream
                .write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
        retry_finished.send(()).unwrap();
    });
    let server = tokio::spawn(async move {
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(welcome("first")).await.unwrap();
        loop {
            tokio::select! {
                result = &mut retry_seen => {
                    result.unwrap();
                    break;
                }
                message = socket.next() => {
                    panic!("WebSocket unexpectedly closed or sent a message: {message:?}");
                }
                _ = tokio::time::sleep(Duration::from_secs(2)) => {
                    socket.send(Message::Text(json!({
                        "metadata": {"message_type": "session_keepalive"},
                        "payload": {}
                    }).to_string().into())).await.unwrap();
                }
            }
        }
    });
    let client = tokio::spawn(async move {
        let mut auth = auth::Auth::new(
            "client".into(),
            "test-token".into(),
            None,
            None,
            "unused".into(),
        )
        .unwrap();
        let wanted = ["alice", "bob"].map(|name| config::Subscription {
            username: name.into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": name}),
        });
        eventsub_loop(
            &reqwest::Client::new(),
            &mut auth,
            EventSubConfig {
                client_id: "client",
                user_id: "user",
                wanted: &wanted,
                ignored_users: &[],
                show_keepalive: false,
                eventsub_url: &websocket_url,
                api_url: &api_url,
                streams_url: None,
            },
            None,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(37), server)
        .await
        .unwrap()
        .unwrap();
    api.await.unwrap();
    client.abort();
}

#[tokio::test]
async fn reconnects_after_close_and_migrates_without_resubscribing() {
    let websocket_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let migration_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let websocket_url = format!("ws://{}", websocket_listener.local_addr().unwrap());
    let migration_url = format!("ws://{}", migration_listener.local_addr().unwrap());
    let api_url = format!("http://{}", api_listener.local_addr().unwrap());

    let api = tokio::spawn(async move {
        for status in ["202 Accepted", "202 Accepted"] {
            let (mut stream, _) = api_listener.accept().await.unwrap();
            let mut request = [0; 8192];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream
                .write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        }
        api_listener
    });
    let server =
        tokio::spawn(async move {
            let (stream, _) = websocket_listener.accept().await.unwrap();
            let mut second = accept_async(stream).await.unwrap();
            second.send(welcome("second")).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            second.close(None).await.unwrap();

            let (stream, _) = websocket_listener.accept().await.unwrap();
            let mut old = accept_async(stream).await.unwrap();
            old.send(welcome("third")).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            old.send(Message::Text(
                json!({
                    "metadata": {"message_type": "session_reconnect"},
                    "payload": {"session": {"reconnect_url": migration_url}}
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
            let (stream, _) = migration_listener.accept().await.unwrap();
            let mut new = accept_async(stream).await.unwrap();
            old.send(Message::Text(json!({
            "metadata": {"message_type": "notification", "subscription_type": "stream.online"},
            "payload": {"event": {"broadcaster_user_name": "example"}}
        }).to_string().into())).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            new.send(welcome("migrated")).await.unwrap();
            assert!(old.next().await.is_none_or(|result| result.is_err()));
            new
        });
    let client = tokio::spawn(async move {
        let mut auth = auth::Auth::new(
            "client".into(),
            "test-token".into(),
            None,
            None,
            "unused".into(),
        )
        .unwrap();
        let wanted = [config::Subscription {
            username: "example".into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "1"}),
        }];
        eventsub_loop(
            &reqwest::Client::new(),
            &mut auth,
            EventSubConfig {
                client_id: "client",
                user_id: "user",
                wanted: &wanted,
                ignored_users: &[],
                show_keepalive: false,
                eventsub_url: &websocket_url,
                api_url: &api_url,
                streams_url: None,
            },
            None,
        )
        .await
    });
    let new = tokio::time::timeout(Duration::from_secs(12), server)
        .await
        .unwrap()
        .unwrap();
    let api_listener = api.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(300), api_listener.accept())
            .await
            .is_err()
    );
    client.abort();
    drop(new);
}

#[tokio::test]
async fn reconnects_when_keepalive_stops_even_if_pings_continue() {
    let websocket_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let websocket_url = format!("ws://{}", websocket_listener.local_addr().unwrap());
    let api_url = format!("http://{}", api_listener.local_addr().unwrap());
    let api = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = api_listener.accept().await.unwrap();
            let mut request = [0; 8192];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        }
    });
    let server = tokio::spawn(async move {
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        let mut message = match welcome("first") {
            Message::Text(text) => serde_json::from_str::<Value>(&text).unwrap(),
            _ => unreachable!(),
        };
        message["payload"]["session"]["keepalive_timeout_seconds"] = json!(1);
        socket
            .send(Message::Text(message.to_string().into()))
            .await
            .unwrap();
        socket.send(Message::Ping(vec![1].into())).await.unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Pong(_)))));
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut next = accept_async(stream).await.unwrap();
        next.send(welcome("second")).await.unwrap();
        next
    });
    let client = tokio::spawn(async move {
        let mut auth = auth::Auth::new(
            "client".into(),
            "test-token".into(),
            None,
            None,
            "unused".into(),
        )
        .unwrap();
        let wanted = [config::Subscription {
            username: "example".into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "1"}),
        }];
        eventsub_loop(
            &reqwest::Client::new(),
            &mut auth,
            EventSubConfig {
                client_id: "client",
                user_id: "user",
                wanted: &wanted,
                ignored_users: &[],
                show_keepalive: false,
                eventsub_url: &websocket_url,
                api_url: &api_url,
                streams_url: None,
            },
            None,
        )
        .await
    });
    let next = tokio::time::timeout(Duration::from_secs(8), server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), api)
        .await
        .unwrap()
        .unwrap();
    client.abort();
    drop(next);
}

#[tokio::test]
async fn failed_migration_creates_a_fresh_session() {
    let websocket_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let migration_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let websocket_url = format!("ws://{}", websocket_listener.local_addr().unwrap());
    let migration_url = format!("ws://{}", migration_listener.local_addr().unwrap());
    let api_url = format!("http://{}", api_listener.local_addr().unwrap());
    let api = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = api_listener.accept().await.unwrap();
            let mut request = [0; 8192];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        }
    });
    let server = tokio::spawn(async move {
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut socket = accept_async(stream).await.unwrap();
        socket.send(welcome("first")).await.unwrap();
        socket
            .send(Message::Text(
                json!({
                    "metadata": {"message_type": "session_reconnect"},
                    "payload": {"session": {"reconnect_url": migration_url}}
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
        let (stream, _) = migration_listener.accept().await.unwrap();
        let mut failed = accept_async(stream).await.unwrap();
        failed.close(None).await.unwrap();
        let (stream, _) = websocket_listener.accept().await.unwrap();
        let mut next = accept_async(stream).await.unwrap();
        next.send(welcome("second")).await.unwrap();
        next
    });
    let client = tokio::spawn(async move {
        let mut auth = auth::Auth::new(
            "client".into(),
            "test-token".into(),
            None,
            None,
            "unused".into(),
        )
        .unwrap();
        let wanted = [config::Subscription {
            username: "example".into(),
            event_type: "stream.online".into(),
            version: "1".into(),
            condition: json!({"broadcaster_user_id": "1"}),
        }];
        eventsub_loop(
            &reqwest::Client::new(),
            &mut auth,
            EventSubConfig {
                client_id: "client",
                user_id: "user",
                wanted: &wanted,
                ignored_users: &[],
                show_keepalive: false,
                eventsub_url: &websocket_url,
                api_url: &api_url,
                streams_url: None,
            },
            None,
        )
        .await
    });
    let next = tokio::time::timeout(Duration::from_secs(8), server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), api)
        .await
        .unwrap()
        .unwrap();
    client.abort();
    drop(next);
}

#[test]
fn keepalive_is_hidden_by_default_and_option_is_validated() {
    assert!(!parse_show_keepalive(Err(std::env::VarError::NotPresent)).unwrap());
    assert!(!parse_show_keepalive(Ok("false".into())).unwrap());
    assert!(parse_show_keepalive(Ok("true".into())).unwrap());
    assert!(parse_show_keepalive(Ok("yes".into())).is_err());
}

#[test]
fn keepalive_output_respects_option() {
    let mut output = Vec::new();
    write_keepalive(false, &mut output).unwrap();
    assert!(output.is_empty());
    write_keepalive(true, &mut output).unwrap();
    assert_eq!(output, b"EventSub : keepalive\n");
}

#[test]
fn reads_twitch_notification() {
    for event_type in ["stream.online", "stream.offline", "channel.subscribe"] {
        let message = json!({
            "metadata": {"message_type": "notification", "subscription_type": event_type},
            "payload": {"event": {"broadcaster_user_name": "Example"}}
        });
        let (actual_type, event) = notification(&message).unwrap();
        assert_eq!(actual_type, event_type);
        assert_eq!(event["broadcaster_user_name"], "Example");
    }
}

#[test]
fn rejects_incomplete_notifications() {
    assert!(notification(&json!({"payload": {"event": {}}})).is_err());
    assert!(notification(&json!({"metadata": {"subscription_type": "stream.online"}})).is_err());
}
