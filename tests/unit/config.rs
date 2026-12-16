use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn configured_ignored_users_filter_chat_and_legacy_arrays_remain_supported() {
    let settings = parse(
        serde_json::from_value(json!({
            "ignored_users": ["  NiGhTbOt  ", "CustomBot"],
            "channels": [{"username": "alice", "events": ["channel.chat.message"]}]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(settings.ignored_users, ["nightbot", "custombot"]);
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    let mut event = json!({
        "broadcaster_user_name": "Alice",
        "chatter_user_login": "CUSTOMBOT",
        "chatter_user_name": "CustomBot",
        "message": {"text": "hello"}
    });
    crate::events::dispatch(
        "channel.chat.message",
        &event,
        Some(&sender),
        &settings.ignored_users,
    );
    assert!(receiver.try_recv().is_err());
    event["chatter_user_login"] = json!("viewer");
    crate::events::dispatch(
        "channel.chat.message",
        &event,
        Some(&sender),
        &settings.ignored_users,
    );
    assert!(matches!(
        receiver.try_recv(),
        Ok(crate::gui::GuiEvent::Chat(_))
    ));

    let legacy = parse(
        serde_json::from_value(json!([
            {"username": "alice", "events": ["channel.chat.message"]}
        ]))
        .unwrap(),
    )
    .unwrap();
    assert!(legacy.ignored_users.is_empty());
    let omitted = parse(
        serde_json::from_value(json!({
            "channels": [{"username": "alice", "events": ["channel.chat.message"]}]
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(omitted.ignored_users.is_empty());
    let invalid = serde_json::from_value(json!({
        "ignored_users": ["  "],
        "channels": [{"username": "alice", "events": ["channel.chat.message"]}]
    }))
    .unwrap();
    assert!(parse(invalid).is_err());
}

#[tokio::test]
async fn resolves_each_username_and_builds_requested_subscriptions() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 8192];
        let count = socket.read(&mut request).await.unwrap();
        let request = String::from_utf8_lossy(&request[..count]);
        assert!(request.contains("login=alice"));
        assert!(request.contains("login=bob"));
        let body = r#"{"data":[{"id":"11","login":"alice"},{"id":"22","login":"bob"}]}"#;
        socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(), body
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
    });
    let channels: Vec<Channel> = serde_json::from_value(json!([
        {"username": "alice", "events": ["stream.online", "stream.offline"]},
        {"username": "bob", "events": [
            "channel.chat.message",
            {"type": "channel.follow", "version": "2", "condition": {
                "broadcaster_user_id": "$broadcaster_id", "moderator_user_id": "$user_id"
            }}
        ]}
    ]))
    .unwrap();

    let resolved = resolve_with_url(
        &Client::new(),
        "token",
        "client",
        "33",
        channels,
        &format!("http://{address}/users"),
    )
    .await
    .unwrap();
    server.await.unwrap();

    assert!(resolved.missing_usernames.is_empty());
    let subscriptions = resolved.subscriptions;
    assert_eq!(subscriptions.len(), 4);
    assert_eq!(subscriptions[0].username, "alice");
    assert_eq!(subscriptions[0].event_type, "stream.online");
    assert_eq!(
        subscriptions[0].condition,
        json!({"broadcaster_user_id": "11"})
    );
    assert_eq!(subscriptions[1].event_type, "stream.offline");
    assert_eq!(subscriptions[2].username, "bob");
    assert_eq!(
        subscriptions[2].condition,
        json!({"broadcaster_user_id": "22", "user_id": "33"})
    );
    assert_eq!(subscriptions[3].version, "2");
    assert_eq!(
        subscriptions[3].condition,
        json!({"broadcaster_user_id": "22", "moderator_user_id": "33"})
    );
}

#[tokio::test]
async fn isolates_malformed_username_when_twitch_rejects_a_batch() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 8192];
            let count = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..count]);
            let (status, body) = if request.contains("login=invalid") {
                ("400 Bad Request", r#"{"message":"Invalid login"}"#)
            } else {
                ("200 OK", r#"{"data":[{"id":"11","login":"alice"}]}"#)
            };
            socket.write_all(format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ).as_bytes()).await.unwrap();
        }
    });
    let channels = serde_json::from_value(json!([
        {"username": "alice", "events": ["stream.online"]},
        {"username": "invalid", "events": ["channel.chat.message"]}
    ]))
    .unwrap();
    let resolved = resolve_with_url(
        &Client::new(),
        "token",
        "client",
        "33",
        channels,
        &format!("http://{address}/users"),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(resolved.missing_usernames, ["invalid"]);
    assert_eq!(resolved.subscriptions.len(), 1);
    assert_eq!(resolved.subscriptions[0].username, "alice");
}

#[test]
fn reports_unknown_event_and_invalid_custom_condition() {
    let ids = HashMap::from([("alice".to_owned(), "11".to_owned())]);
    let unknown: Vec<Channel> = serde_json::from_value(json!([
        {"username": "alice", "events": ["not.an.event"]}
    ]))
    .unwrap();
    assert!(format!("{:#}", prepare(unknown, &ids, "33").err().unwrap()).contains("not.an.event"));

    let invalid: Vec<Channel> = serde_json::from_value(json!([
        {"username": "alice", "events": [{"type": "custom", "version": "1", "condition": []}]}
    ]))
    .unwrap();
    assert!(prepare(invalid, &ids, "33").is_err());
}

#[test]
fn expands_all_excludes_types_and_deduplicates_subscriptions() {
    let ids = HashMap::from([("alice".to_owned(), "11".to_owned())]);
    let channels: Vec<Channel> = serde_json::from_value(json!([{
        "username": "alice",
        "events": ["all", "stream.online", {
            "type": "stream.online", "version": "1",
            "condition": {"broadcaster_user_id": "$broadcaster_id"}
        }],
        "exclude_events": ["channel.follow", "channel.bits.use"]
    }]))
    .unwrap();
    let subscriptions = prepare(channels, &ids, "33").unwrap().subscriptions;
    assert_eq!(subscriptions.len(), EVENTS.len() - 2);
    assert!(
        !subscriptions
            .iter()
            .any(|s| s.event_type == "channel.follow" || s.event_type == "channel.bits.use")
    );
    let raid = subscriptions
        .iter()
        .find(|s| s.event_type == "channel.raid")
        .unwrap();
    assert_eq!(raid.condition, json!({"to_broadcaster_user_id": "11"}));
    let moderate = subscriptions
        .iter()
        .find(|s| s.event_type == "channel.moderate")
        .unwrap();
    assert_eq!(moderate.version, "2");
    assert_eq!(
        moderate.condition,
        json!({"broadcaster_user_id": "11", "moderator_user_id": "33"})
    );
    let chat = subscriptions
        .iter()
        .find(|s| s.event_type == "channel.chat.message")
        .unwrap();
    assert_eq!(
        chat.condition,
        json!({"broadcaster_user_id": "11", "user_id": "33"})
    );
}

#[test]
fn public_private_and_chat_selectors_and_custom_exclusions() {
    let ids = HashMap::from([("alice".to_owned(), "11".to_owned())]);
    for (selector, expected) in [
        ("public", vec!["stream.online", "channel.chat.message"]),
        ("private", vec!["channel.follow", "channel.subscribe"]),
        ("chat", vec!["channel.chat.message", "channel.chat.clear"]),
    ] {
        let channels = serde_json::from_value(json!([{
            "username": "alice", "events": selector
        }]))
        .unwrap();
        let subscriptions = prepare(channels, &ids, "33").unwrap().subscriptions;
        for event in expected {
            assert!(subscriptions.iter().any(|s| s.event_type == event));
        }
        assert_eq!(
            subscriptions
                .iter()
                .any(|s| s.event_type == "channel.follow"),
            selector == "private"
        );
        assert_eq!(
            subscriptions
                .iter()
                .any(|s| s.event_type == "stream.online"),
            selector == "public"
        );
    }

    let channels = serde_json::from_value(json!([{
        "username": "alice",
        "events": ["stream.online", {"type": "custom.type", "version": "1", "condition": {}}],
        "exclude_events": ["custom.type"]
    }]))
    .unwrap();
    let subscriptions = prepare(channels, &ids, "33").unwrap().subscriptions;
    assert_eq!(subscriptions.len(), 1);
    assert_eq!(subscriptions[0].event_type, "stream.online");
}

#[test]
fn skips_missing_users_and_keeps_valid_subscriptions() {
    let ids = HashMap::from([("alice".to_owned(), "11".to_owned())]);
    let channels = serde_json::from_value(json!([
        {"username": "missing", "events": ["stream.online"]},
        {"username": "alice", "events": ["stream.offline"]},
        {"username": "missing2", "events": ["channel.chat.message"]}
    ]))
    .unwrap();
    let resolved = prepare(channels, &ids, "33").unwrap();
    assert_eq!(resolved.missing_usernames, ["missing", "missing2"]);
    assert_eq!(resolved.subscriptions.len(), 1);
    assert_eq!(resolved.subscriptions[0].username, "alice");
    assert_eq!(resolved.subscriptions[0].event_type, "stream.offline");
}

#[test]
fn all_missing_users_produce_no_subscriptions() {
    let channels = serde_json::from_value(json!([
        {"username": "missing", "events": ["stream.online"]}
    ]))
    .unwrap();
    let resolved = prepare(channels, &HashMap::new(), "33").unwrap();
    assert_eq!(resolved.missing_usernames, ["missing"]);
    assert!(resolved.subscriptions.is_empty());
}

#[test]
fn rejects_unknown_exclusions_and_empty_results() {
    let ids = HashMap::from([("alice".to_owned(), "11".to_owned())]);
    let channels = serde_json::from_value(json!([{
        "username": "alice", "events": "all", "exclude_events": ["stream.onlne"]
    }]))
    .unwrap();
    assert!(format!("{:#}", prepare(channels, &ids, "33").err().unwrap()).contains("stream.onlne"));
    let channels = serde_json::from_value(json!([{
        "username": "alice", "events": ["stream.online"], "exclude_events": ["stream.online"]
    }]))
    .unwrap();
    assert!(prepare(channels, &ids, "33").is_err());
}
