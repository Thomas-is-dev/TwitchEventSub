use serde_json::Value;

pub fn handle(
    event_type: &str,
    event: &Value,
    gui: Option<&crate::gui::GuiSender>,
    ignored_users: &[String],
) -> bool {
    match event_type {
        "stream.online" => {
            console_out!("[{}] {event}", tr!(stream_online));
            true
        }
        "stream.offline" => {
            console_out!("[{}] {event}", tr!(stream_offline));
            true
        }
        "channel.chat.message" => {
            if event["chatter_user_login"].as_str().is_some_and(|login| {
                ignored_users
                    .iter()
                    .any(|name| login.eq_ignore_ascii_case(name))
            }) {
                return true;
            }
            if event["broadcaster_user_name"].is_string()
                && event["chatter_user_name"].is_string()
                && event["message"]["text"].is_string()
            {
                if let Some(gui) = gui {
                    crate::gui::send(gui, crate::gui::GuiEvent::Chat(event.clone()));
                }
            } else {
                console_err!("{}", tr!(invalid_chat_message));
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "../tests/unit/handlers.rs"]
mod tests;
