use super::*;
use serde_json::json;

#[test]
fn handles_stream_events_and_leaves_other_events_to_dispatch() {
    let event = json!({"broadcaster_user_name": "Example"});
    assert!(handle("stream.online", &event, None, &[]));
    assert!(handle("stream.offline", &event, None, &[]));
    assert!(!handle("channel.subscribe", &event, None, &[]));
}

#[test]
fn sends_chat_to_window_except_ignored_users() {
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    let mut event = json!({
        "broadcaster_user_name": "Example",
        "chatter_user_login": "NiGhTbOt",
        "chatter_user_name": "Nightbot",
        "message": {"text": "hello"}
    });
    let ignored = vec!["nightbot".to_owned()];
    assert!(handle(
        "channel.chat.message",
        &event,
        Some(&sender),
        &ignored
    ));
    assert!(receiver.try_recv().is_err());
    assert!(handle("channel.chat.message", &event, Some(&sender), &[]));
    assert!(matches!(
        receiver.try_recv(),
        Ok(crate::gui::GuiEvent::Chat(_))
    ));
    event["chatter_user_login"] = json!("viewer");
    assert!(handle(
        "channel.chat.message",
        &event,
        Some(&sender),
        &ignored
    ));
    assert!(matches!(
        receiver.try_recv(),
        Ok(crate::gui::GuiEvent::Chat(_))
    ));
}

#[test]
fn malformed_chat_does_not_fall_back_to_console_json() {
    let (sender, receiver) = std::sync::mpsc::sync_channel(4);
    assert!(handle(
        "channel.chat.message",
        &json!({}),
        Some(&sender),
        &[]
    ));
    assert!(receiver.try_recv().is_err());
}
