use serde_json::Value;

pub fn dispatch(
    event_type: &str,
    event: &Value,
    gui: Option<&crate::gui::GuiSender>,
    ignored_users: &[String],
) {
    if crate::handlers::handle(event_type, event, gui, ignored_users) {
        return;
    }

    match event_type {
        "channel.follow" => log_event(tr!(follow), event),
        "channel.subscribe" => log_event(tr!(subscribe), event),
        "channel.subscription.message" => log_event(tr!(resub), event),
        "channel.subscription.gift" => log_event(tr!(gift_sub), event),
        "channel.subscription.end" => log_event(tr!(subscription_end), event),
        "channel.bits.use" => log_event("BITS", event),
        "channel.raid" => log_event("RAID", event),
        "channel.update" => log_event(tr!(channel_update), event),
        "channel.chat.message" => console_err!("{}", tr!(invalid_chat_message)),
        "channel.chat.notification" => log_event(tr!(chat_notification), event),
        "channel.chat.message_delete" => log_event(tr!(message_delete), event),
        "channel.chat.clear" => log_event(tr!(chat_clear), event),
        "channel.channel_points_custom_reward_redemption.add" => {
            log_event(tr!(points_redemption), event)
        }
        "channel.channel_points_custom_reward_redemption.update" => {
            log_event(tr!(points_update), event)
        }
        "channel.ban" => log_event(tr!(ban), event),
        "channel.unban" => log_event(tr!(unban), event),
        "channel.moderate" => log_event("MODERATION", event),
        "channel.moderator.add" => log_event(tr!(moderator_add), event),
        "channel.moderator.remove" => log_event(tr!(moderator_remove), event),
        "channel.hype_train.begin" => log_event(tr!(hype_train_begin), event),
        "channel.hype_train.progress" => log_event(tr!(hype_train_progress), event),
        "channel.hype_train.end" => log_event(tr!(hype_train_end), event),
        "automod.message.hold" => log_event(tr!(automod_hold), event),
        "automod.message.update" => log_event(tr!(automod_update), event),
        "channel.shoutout.create" => log_event(tr!(shoutout_create), event),
        "channel.shoutout.receive" => log_event(tr!(shoutout_receive), event),
        "channel.charity_campaign.donate" => log_event(tr!(charity_donation), event),
        _ => {
            console_out!("[{}: {event_type}] {event}", tr!(unknown_event));
        }
    }
}

fn log_event(name: &str, event: &Value) {
    console_out!("[{name}] {event}");
}
