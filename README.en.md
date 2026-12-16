# Twitch EventSub in Rust

[Français](README.md) | **English**

A Rust starting point for receiving Twitch notifications through EventSub
WebSocket. The former Twitch PubSub has been discontinued; this project uses
its official successor, EventSub.

## Language

The application automatically selects the first supported system language:
French (`fr`) or English (`en`). If none is recognized, it defaults to English.
JSON data and errors provided directly by Twitch or external libraries remain
in their original language.
Each console message starts with the local date and time:
`[DD/MM/YYYY HH:MM:SS]` in French or `[MM/DD/YYYY HH:MM:SS]` in English.
To keep this prefix in custom handlers, use `console_out!` instead of `println!`
and `console_err!` instead of `eprintln!`.

Translations are stored in `src/i18n/en.rs` and `src/i18n/fr.rs`. To add a
language, create a catalog with the same keys and arguments, then add its
detection and selection to `src/i18n.rs`. Keys and formats used by the code are
checked at compile time.

## Requirements

- Rust 1.88 or newer (2024 edition)
- A registered Twitch application
- A user access token suitable for the requested events
- The OAuth scopes required by each event type

## Configuration

1. Copy `.env.example` to `.env`.
2. Set `TWITCH_CLIENT_ID` and `TWITCH_ACCESS_TOKEN` as explained below.
3. Use a **user access token** obtained with this application, without a `Bearer`
   or `OAuth` prefix. An app access token does not work with EventSub WebSocket.
4. Copy `channels.example.json` to `channels.json`, then replace the examples
   with the Twitch logins and events to follow. `channels.json` is ignored by
   Git, so your local preferences won't be published. Restart after changing it.

### Obtaining a user access token

The **client secret is not the token**. Do not put it in `TWITCH_ACCESS_TOKEN`.
The following method is suitable for local testing; for a long-lived application,
Twitch recommends the OAuth flow with
[PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/#pkce-enhanced-authorization-code-grant-flow).

1. Open the [Twitch developer console](https://dev.twitch.tv/console/apps),
   choose **Manage** on your application, and copy its **Client ID**.
2. Under **OAuth Redirect URLs**, add exactly `http://localhost:3000`, click
   **Add**, and save the application.
3. In PowerShell, replace `YOUR_CLIENT_ID` with this application's client ID and
   run these lines. They generate a Twitch URL and a random `state` value; they do
   not require the client secret.

   ```powershell
   $clientId = "YOUR_CLIENT_ID"
   $bytes = New-Object byte[] 16
   $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
   try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
   $state = [BitConverter]::ToString($bytes).Replace('-', '').ToLowerInvariant()
   "https://id.twitch.tv/oauth2/authorize?response_type=token&client_id=$clientId&redirect_uri=http%3A%2F%2Flocalhost%3A3000&scope=&state=$state"
   ```

4. Open the displayed URL in a browser, sign in to the desired Twitch account,
   and authorize the application. The `localhost` page may show a connection
   error: look at the browser's address bar.
5. Check that the value after `state=` matches `$state` in PowerShell (`$state`
   displays its value). If it differs, do not use the token. Copy only the value
   after `access_token=` and before the next `&`; do not copy the full URL or
   the client secret.
6. Set these lines in `.env` to the values obtained:

   ```dotenv
   TWITCH_CLIENT_ID=YOUR_CLIENT_ID
   TWITCH_ACCESS_TOKEN=YOUR_USER_ACCESS_TOKEN
   ```

   Do not add a `Bearer` or `oauth:` prefix. The client secret does not need to
   be in `.env`. Never share the token, secret, or full redirect URL.
7. Run `cargo run -- --check-auth`: `[AUTH OK]` confirms validation. Then run
   `cargo run`.

This URL requests a token without scopes, which is enough for `stream.online` and
`stream.offline`. For paid subscriptions of the signed-in broadcaster, replace
`scope=` in the URL with `scope=channel%3Aread%3Asubscriptions` before opening it.
Other events require other scopes and identities.

### Automatic token refresh

Optionally add the refresh token obtained with your user access token to `.env`:

```dotenv
TWITCH_REFRESH_TOKEN=YOUR_REFRESH_TOKEN
TWITCH_CLIENT_SECRET=YOUR_CLIENT_SECRET
```

The client secret is required for a **confidential** Twitch application; omit
that line for a public client. The refresh token, access token, and client ID
must come from the same authorization and application. The implicit flow above
**does not provide a refresh token**: use a Twitch flow that supports refresh,
such as [Authorization Code or PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/).

If Twitch rejects the access token during validation, the program attempts to
refresh it; during execution, it then reconnects EventSub. On Windows, refreshed
tokens are saved in Windows Credential Manager (service `twitch-events`, account
matching the client ID). If an existing `.twitch-tokens.json` matches the
authorization, it is copied to Credential Manager and removed after the save is
confirmed. If removal fails, the application reports an error; delete the file
manually.

On other systems, refreshed tokens are still saved in plaintext in
`.twitch-tokens.json`. The `.env` file also contains plaintext secrets on every
system: protect their permissions and do not share them. These files are ignored
by Git. Run only one instance at a time. Changing the configured refresh token
allows a new authorization to be used. If refresh fails, check the credentials
or reauthorize the application.

#### Alternative: Twitch Token Generator

[Twitch Token Generator](https://twitchtokengenerator.com/) is an unofficial
third-party service: use it only if you trust it. It receives the generated
tokens and the permissions you grant. Prefer the official method above for your
own application.

For testing, select **Custom Scope Token**, choose only the scopes you need, and
authorize the Twitch account concerned. Without custom configuration, the site
uses its shared application: copy **both** the displayed `Access token` and
`Client ID` into `TWITCH_ACCESS_TOKEN` and `TWITCH_CLIENT_ID` in `.env`,
respectively. Do not mix this token with another application's client ID.

Do not enter your client secret on this site. Its shared application is intended
for testing, not production. Then test with `cargo run -- --check-auth`. This
program cannot refresh its token without that application's credentials; use
your own application for automatic refresh.

### Choosing channels

```json
{
  "ignored_users": ["nightbot", "moobot", "wizebot", "streamelements"],
  "channels": [
    {"username": "first_channel", "events": ["stream.online", "stream.offline"]},
    {"username": "another_channel", "events": ["stream.online", "channel.raid"]}
  ]
}
```

`ignored_users` lists logins whose messages are hidden in all chats, regardless
of case. Edit the list or use `[]` to disable filtering. If omitted, no users are
ignored. The old array format is still supported, but does not filter users: use
the object format above to enable filtering. Restart after changes.

The program automatically looks up the Twitch ID for each login. It reports
unknown logins and unrecognized events. If a login is missing or rejected as
invalid, valid channels continue to be monitored, but the chat window is not opened
and their chat messages are not visible. Correct `channels.json` and restart to
show the window again. If no channels are valid, the program remains idle; use
`Ctrl+C` to stop it. The old `TWITCH_BROADCASTER_ID` variable
is no longer used and can be removed from `.env`. `channel.raid` follows raids
**to** the configured channel.

#### Event selection and permissions

```json
{
  "ignored_users": ["nightbot", "moobot", "wizebot", "streamelements"],
  "channels": [
    {"username": "another_channel", "events": "public",
     "exclude_events": ["channel.chat.message"]},
    {"username": "my_channel", "events": ["all"],
     "exclude_events": ["channel.chat.message", "channel.follow"]}
  ]
}
```

`events` accepts a list of names or custom objects, or a single selector.
Selectors can be combined with names and objects in a list. Identical
subscriptions are deduplicated. Optional `exclude_events` excludes every
subscription of each named type, including custom objects. Unknown exclusion
names are rejected.

- `all`: all types in the built-in channel catalog, public and private.
- `public`: events requiring no broadcaster authorization **and** chat events
  accessible to the reading account.
- `chat`: only those chat events.
- `private`: events requiring broadcaster or channel moderator permissions.

This classification describes EventSub access, not necessarily whether the data
is visible on Twitch's website. The public events requiring no scope are
`stream.online`, `stream.offline`, `channel.update`, `channel.raid`,
`channel.shared_chat.begin`, `channel.shared_chat.update` and
`channel.shared_chat.end`. Chat events require `user:read:chat` on the reader's
token and the reader must be able to join the chat. The
`channel.chat.user_message_hold` and `channel.chat.user_message_update` events
concern the signed-in user's messages, not all held messages.

Private events include subscriptions, Bits, channel points, polls, predictions,
goals, Hype Trains, charity campaigns, ads, and moderation actions. They require
event-specific scopes and, depending on the type, the broadcaster's token or an
authorized moderator's token. For example, `channel.follow` requires
`moderator:read:followers` and broadcaster or moderator status;
`channel.subscribe` requires `channel:read:subscriptions` and the broadcaster's
token. Moderator status does not grant access to every private event. Beta Guest
Star events can require a separate Guest Star moderator role.

`all` attempts the catalog subscriptions; it does not bypass permissions.
Twitch refusals are reported individually and other subscriptions remain active.
Twitch subscription and chat limits apply. The versioned catalog in
`src/event_catalog.rs` covers the channel WebSocket types listed in Twitch's
documentation, one version per type; application, user, or other-transport
events are not included automatically. New Twitch types are not added
automatically. A custom object can specify another version or condition, but
cannot bypass Twitch's restrictions. See the
[EventSub reference](https://dev.twitch.tv/docs/eventsub/reference/) for each
type's exact scopes, conditions, versions, and restrictions.

Technical `keepalive` messages are hidden by default. To display them, add
`TWITCH_SHOW_KEEPALIVE=true` to `.env`; use `false` to hide them again, then
restart. This option does not change notifications: `stream.online` and
`stream.offline` report received state changes. A separate snapshot is displayed
at startup and after reconnection; it is not dispatched to handlers. API errors
are reported without treating channels as offline.

### Reconnection

The program responds to WebSocket pings, including before the welcome message.
If the WebSocket closes, encounters an error, or receives no notifications or
keepalive messages for too long, the program reconnects and recreates the
configured subscriptions. Attempts are progressively spaced from 1 to 60
seconds. Twitch does not replay events missed during an interruption.

When Twitch requests a `session_reconnect` migration, the old connection stays
active until the new one receives its welcome message; Twitch then transfers the
subscriptions without recreating them. If migration fails, the program opens a
new session and recreates the subscriptions. Temporary network failures or HTTP
429/5xx errors while creating subscriptions trigger an individual retry after
30 seconds without interrupting active subscriptions while the session remains
open. Revocations are reported. Authorization errors require manual correction.
If token validation or channel
lookup fails at startup, restart the program after correcting the problem;
reconnection applies to the EventSub session.

### Permissions and 401 errors

You can follow public events from multiple channels. `stream.online` and
`stream.offline` require no scope or broadcaster authorization, but a valid user
access token is still required for WebSocket transport. For these events, the
token can belong to an account other than the broadcaster.

Not all events are public. For `channel.subscribe`, `channel.subscription.gift`,
and `channel.subscription.message`, Twitch requires `channel:read:subscriptions`
**and** a token from the broadcaster concerned. A valid personal token therefore
does not grant access to paid subscriptions on other channels. `channel.follow`
requires, among other things, `moderator:read:followers` and an account that is
the broadcaster or a channel moderator. Chat events require, among other things,
`user:read:chat`; other events have their own conditions and scopes. Adding a
scope requires reauthorizing the application and obtaining a new token.

The token is validated with Twitch at startup and then every hour: its client ID
must match `TWITCH_CLIENT_ID`. A 401 error on an event can also indicate a
missing scope or an unauthorized identity; check the displayed message and the
event's requirements in the Twitch documentation. Other events remain active if
only some subscriptions fail. For chat, the identity used is the token's account,
not necessarily the broadcaster.

### Testing authentication

```bash
cargo run -- --check-auth
```

This command validates the token with Twitch and checks that it belongs to the
configured client ID and is a user token. It creates no subscriptions and does
not require `channels.json`. It displays `[AUTH OK]` on success without printing
the token. If a refresh token is configured, it may refresh and save the tokens
when validation returns HTTP 401.

- **HTTP 401 during validation**: Twitch rejected the loaded token. Check
  `TWITCH_ACCESS_TOKEN`, then obtain a new user access token from the application
  matching `TWITCH_CLIENT_ID` if necessary.
- **Different client ID**: the token was obtained for another application.
- **App access token**: EventSub WebSocket requires a user access token.
- **HTTP 401/403 for an event after `[ABONNÉ]` / `[SUBSCRIBED]` or connection**:
  check its scopes and required identity; public events may continue to work.

Variables already set in the environment take precedence over `.env`; check in
particular that an old `TWITCH_ACCESS_TOKEN` is not set there. Do not share tokens
or OAuth redirect URLs. See the
[Twitch token documentation](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/).

## Running

```bash
cargo run
```

A read-only chat window opens alongside the console. Configure
`channel.chat.message` for the channels you want and grant the token the
`user:read:chat` scope. The `ignored_users` filter in `channels.json` applies to the
window. Chat messages appear only in the window, with Twitch badges and username
colors. Global and channel badges are loaded from the Twitch API; their names
appear while loading or when unavailable. The `-` and `+` buttons and editable value at the bottom adjust text
and emote sizes for the session. Text defaults to 20 px, with emotes fitting
within 24 × 24 px at that size. Set `DEFAULT_EMOTE_SIZE` in `src/gui.rs` to
change the base emote size. The checkbox shows or hides the local message
receipt time. Use the down arrow at the bottom to return to the latest messages.
Closing the window stops the program; `cargo run -- --check-auth` still
works without opening one.

To start without the interface, run `cargo run -- --nogui`. Other events still
appear in the console, but chat messages are not displayed. Press `Ctrl+C` to
stop the program.

Twitch, BetterTTV, and 7TV emotes are displayed as images when available.
Animated emotes currently appear as still images. Names remain visible while
loading or if an image fails, and errors appear in the window and console. The
window keeps the last 500 messages and up to 512 images. Once the image cache is
full, new emotes and badges remain text until restart.

To load BetterTTV and 7TV emotes, the program contacts those services and their
CDNs with the followed channels' public IDs; it does not send them the Twitch
token or chat messages. Twitch emotes use Twitch's CDN.

## Repository contents

These are the maintained repository files; `.env`, `channels.json`, and
`target/` are local or generated and are not listed.

```text
.
├── .github/
│   ├── dependabot.yml
│   └── workflows/ci.yml
├── .env.example
├── .gitignore
├── Cargo.lock
├── Cargo.toml
├── LICENSE
├── README.md
├── README.en.md
├── channels.example.json
├── src/
│   ├── auth.rs
│   ├── config.rs
│   ├── console.rs
│   ├── event_catalog.rs
│   ├── events.rs
│   ├── eventsub.rs
│   ├── gui.rs
│   ├── gui/
│   │   └── assets.rs
│   ├── handlers.rs
│   ├── i18n.rs
│   ├── i18n/
│   │   ├── en.rs
│   │   └── fr.rs
│   ├── main.rs
│   ├── streams.rs
│   └── subscriptions.rs
└── tests/unit/
    ├── auth.rs
    ├── config.rs
    ├── console.rs
    ├── eventsub.rs
    ├── gui.rs
    ├── handlers.rs
    ├── i18n.rs
    ├── startup.rs
    ├── streams.rs
    └── subscriptions.rs
```

The predefined names, versions, and categories are listed in
`src/event_catalog.rs`.

For another type, specify its version and condition explicitly in `events`:

```json
{
  "username": "my_channel",
  "events": [
    {
      "type": "channel.follow",
      "version": "2",
      "condition": {
        "broadcaster_user_id": "$broadcaster_id",
        "moderator_user_id": "$user_id"
      }
    }
  ]
}
```

`$broadcaster_id` is the configured login's ID and `$user_id` is the token's user
ID. To act on an event, add a branch to `handle` in `src/handlers.rs` and return
`true`. Without a custom branch, received events remain displayed as JSON by
`src/events.rs`. Online/offline events report changes; the initial snapshot is
displayed separately.

## Important: project status

This repository is a starting point, not a certified exhaustive implementation of
all Twitch events. Conditions, versions, and scopes are specific to each event.
Some events require a different configuration or identity (for example, a
moderator, broadcaster, or chat user).

The client displays received events as JSON so no fields are lost. It does not
yet handle subscription pagination or synchronization.

Official documentation:
- https://dev.twitch.tv/docs/eventsub/
- https://dev.twitch.tv/docs/eventsub/eventsub-subscription-types/
- https://dev.twitch.tv/docs/authentication/

## Developer checks

CI also checks compatibility with Rust 1.88. To run locally the same checks as
the stable-toolchain CI job:

```bash
cargo fmt --all -- --check
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

Dependabot checks Cargo and GitHub Actions updates weekly.

## License

This project is distributed under the MIT License. See [LICENSE](LICENSE).
