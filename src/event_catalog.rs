#[derive(Clone, Copy)]
pub enum Condition {
    Broadcaster,
    Moderator,
    Chat,
    IncomingRaid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Chat,
    Private,
}

pub struct EventDefinition {
    pub name: &'static str,
    pub version: &'static str,
    pub condition: Condition,
    pub visibility: Visibility,
}

macro_rules! catalog {
    ($(($visibility:ident, $condition:ident, $version:literal): $($name:literal),+;)+) => {
        pub static EVENTS: &[EventDefinition] = &[
            $($(EventDefinition {
                name: $name,
                version: $version,
                condition: Condition::$condition,
                visibility: Visibility::$visibility,
            }),+),+
        ];
    };
}

// (visibility, condition, Twitch version): event types.
// Visibility: Public needs no broadcaster authorization; Chat needs the reader's
// scope; Private needs broadcaster or moderator permissions.
// Condition: Broadcaster = channel ID; Moderator = channel + moderator ID;
// Chat = channel + reader ID; IncomingRaid = destination channel ID.
// Version is the EventSub type version ("1", "2", or "beta"), not an event count.
catalog! {
    (Public, Broadcaster, "1"):
        "stream.online", "stream.offline",
        "channel.shared_chat.begin", "channel.shared_chat.end", "channel.shared_chat.update";
    (Public, Broadcaster, "2"): "channel.update";
    (Public, IncomingRaid, "1"): "channel.raid";
    (Chat, Chat, "1"):
        "channel.chat_settings.update", "channel.chat.clear", "channel.chat.clear_user_messages",
        "channel.chat.message", "channel.chat.message_delete", "channel.chat.notification",
        "channel.chat.user_message_hold", "channel.chat.user_message_update";
    (Private, Broadcaster, "1"):
        "channel.ad_break.begin", "channel.bits.use", "channel.cheer",
        "channel.custom_power_up_redemption.add", "channel.subscribe", "channel.subscription.end",
        "channel.subscription.gift", "channel.subscription.message", "channel.vip.add",
        "channel.vip.remove", "channel.ban", "channel.unban", "channel.moderator.add",
        "channel.moderator.remove", "channel.channel_points_custom_reward_redemption.add",
        "channel.channel_points_custom_reward_redemption.update", "channel.channel_points_custom_reward.add",
        "channel.channel_points_custom_reward.remove", "channel.channel_points_custom_reward.update",
        "channel.charity_campaign.donate", "channel.charity_campaign.progress",
        "channel.charity_campaign.start", "channel.charity_campaign.stop",
        "channel.goal.begin", "channel.goal.end", "channel.goal.progress",
        "channel.poll.begin", "channel.poll.end", "channel.poll.progress",
        "channel.prediction.begin", "channel.prediction.end", "channel.prediction.lock",
        "channel.prediction.progress";
    (Private, Broadcaster, "2"):
        "channel.channel_points_automatic_reward_redemption.add",
        "channel.hype_train.begin", "channel.hype_train.progress", "channel.hype_train.end";
    (Private, Moderator, "1"):
        "automod.settings.update", "automod.terms.update", "channel.shoutout.create",
        "channel.shoutout.receive", "channel.shield_mode.begin", "channel.shield_mode.end",
        "channel.suspicious_user.message", "channel.suspicious_user.update",
        "channel.unban_request.create", "channel.unban_request.resolve",
        "channel.warning.acknowledge", "channel.warning.send";
    (Private, Moderator, "2"):
        "channel.follow", "channel.moderate", "automod.message.hold", "automod.message.update";
    (Private, Moderator, "beta"):
        "channel.guest_star_guest.update", "channel.guest_star_session.begin",
        "channel.guest_star_session.end", "channel.guest_star_settings.update";
}
