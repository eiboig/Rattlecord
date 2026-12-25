//! Compares the typed events with twilight-model's, on events in the shapes that Discord documents.

#![recursion_limit = "512"]

use std::{env, io::{Read, Write}, process::{Command, Stdio}};

use serde_json::{Value, json};
use twilight_model::{
    application::interaction::InteractionData,
    gateway::payload::incoming::{GuildCreate, InteractionCreate, MessageCreate, Ready},
};

fn ask(name: &str, data: &Value) -> (u64, u64) {
    let data = data.to_string();
    let mut frame = ((8 + name.len() + data.len()) as u32).to_be_bytes().to_vec();
    frame.push(5);
    frame.extend((name.len() as u64).to_be_bytes());
    frame.extend(name.bytes());
    frame.extend(data.bytes());
    let probe = env::var_os("RATTLECORD_PROBE").expect("set RATTLECORD_PROBE to the built probe");
    let mut child = Command::new(probe).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&frame).unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    assert!(child.wait().unwrap().success());
    let number = |at: usize| u64::from_be_bytes(out[at..at + 8].try_into().unwrap());
    (number(0), number(8))
}

/// The probe's hash.
struct Hash(u64);

impl Hash {
    fn new() -> Self {
        Self(14_695_981_039_346_656_037)
    }
    fn bytes(mut self, bytes: &[u8]) -> Self {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(1_099_511_628_211);
        }
        self
    }
    fn id(self, id: u64) -> Self {
        self.bytes(&id.to_be_bytes())
    }
    fn text(self, text: &str) -> Self {
        self.bytes(b"\"").bytes(text.as_bytes()).bytes(&[255])
    }
    fn some_text(self, text: Option<&str>) -> Self {
        match text {
            Some(text) => self.bytes(b"+").bytes(text.as_bytes()).bytes(&[255]),
            None => self.bytes(b"-"),
        }
    }
}

fn user(id: &str) -> Value {
    json!({"id": id, "username": "nelly", "discriminator": "0", "global_name": "Nelly 🦛", "avatar": null, "public_flags": 0})
}

fn member() -> Value {
    json!({"roles": ["41771983423143936"], "nick": null, "avatar": null, "joined_at": "2021-05-01T12:00:00.000000+00:00",
        "premium_since": null, "deaf": false, "mute": false, "flags": 0, "pending": false, "communication_disabled_until": null,
        "permissions": "2147483647"})
}

fn message() -> Value {
    json!({"id": "334385199974967042", "type": 0, "channel_id": "290926798999357250", "content": "say \"hi\"\n\u{1f99b} \\ \u{1}",
        "author": user("53908099506183680"), "attachments": [], "embeds": [], "mentions": [], "mention_roles": [], "mention_everyone": false,
        "pinned": false, "tts": false, "timestamp": "2017-07-11T17:27:07.299000+00:00", "edited_timestamp": null, "flags": 0, "components": []})
}

fn check_message(data: &Value) {
    let it: MessageCreate = serde_json::from_value(data.clone()).unwrap();
    let hash = Hash::new().id(it.id.get()).id(it.channel_id.get()).id(it.guild_id.map_or(0, |it| it.get())).id(it.author.id.get())
        .bytes(if it.author.bot { b"t" } else { b"f" }).text(&it.content);
    assert_eq!(ask("MESSAGE_CREATE", data), (3, hash.0), "{data}");
}

#[test]
fn messages_match_twilights() {
    let direct = message();
    check_message(&direct);
    let mut in_server = direct.clone();
    in_server["guild_id"] = json!("290926798626357999");
    in_server["member"] = member();
    check_message(&in_server);
    let mut from_bot = in_server;
    from_bot["author"]["bot"] = json!(true);
    from_bot["content"] = json!("");
    check_message(&from_bot);
}

#[test]
fn ready_matches_twilights() {
    let mut me = user("1");
    me["bot"] = json!(true);
    me["mfa_enabled"] = json!(false);
    me["verified"] = json!(true);
    me["email"] = json!(null);
    me["flags"] = json!(0);
    let data = json!({"v": 10, "user": me, "guilds": [{"id": "290926798626357999", "unavailable": true}], "session_id": "ab\u{e9}12",
        "resume_gateway_url": "wss://gateway-us-east1-b.discord.gg", "shard": [0, 1], "application": {"id": "2", "flags": 0}});
    let it: Ready = serde_json::from_value(data.clone()).unwrap();
    let hash = Hash::new().id(it.user.id.get()).id(it.application.id.get()).text(&it.session_id).text(&it.resume_gateway_url);
    assert_eq!(ask("READY", &data), (1, hash.0));
}

#[test]
fn guilds_match_twilights() {
    let data = json!({"id": "290926798626357999", "name": "Frogs \"&\" toads", "icon": null, "splash": null, "discovery_splash": null,
        "owner_id": "53908099506183680", "afk_channel_id": null, "afk_timeout": 300, "verification_level": 0,
        "default_message_notifications": 0, "explicit_content_filter": 0, "roles": [], "emojis": [], "features": [], "mfa_level": 0,
        "application_id": null, "system_channel_id": null, "system_channel_flags": 0, "rules_channel_id": null, "vanity_url_code": null,
        "description": null, "banner": null, "premium_tier": 0, "premium_subscription_count": 0, "preferred_locale": "en-US",
        "public_updates_channel_id": null, "nsfw_level": 0, "premium_progress_bar_enabled": false, "joined_at": "2021-05-01T12:00:00.000000+00:00",
        "large": false, "unavailable": false, "member_count": 1, "voice_states": [], "members": [], "channels": [], "threads": [],
        "presences": [], "stage_instances": [], "guild_scheduled_events": [], "soundboard_sounds": [], "stickers": [],
        "safety_alerts_channel_id": null});
    let GuildCreate::Available(it) = serde_json::from_value(data.clone()).unwrap() else { panic!("an available guild") };
    assert_eq!(ask("GUILD_CREATE", &data), (2, Hash::new().id(it.id.get()).id(it.owner_id.get()).text(&it.name).0));
    // One that is down has no name, so it isn't typed.
    assert_eq!(ask("GUILD_CREATE", &json!({"id": "290926798626357999", "unavailable": true})), (0, 2));
}

fn check_interaction(data: &Value) {
    let it: InteractionCreate = serde_json::from_value(data.clone()).unwrap();
    let (command, component) = match &it.data {
        Some(InteractionData::ApplicationCommand(it)) => (Some(it.name.as_str()), None),
        Some(InteractionData::MessageComponent(it)) => (None, Some(it.custom_id.as_str())),
        Some(InteractionData::ModalSubmit(it)) => (None, Some(it.custom_id.as_str())),
        _ => (None, None),
    };
    #[allow(deprecated)]
    let channel = it.channel_id.or(it.channel.as_ref().map(|it| it.id));
    let hash = Hash::new().bytes(&[it.kind as u8]).id(it.id.get()).id(it.application_id.get()).text(&it.token)
        .id(it.author_id().unwrap().get()).id(it.guild_id.map_or(0, |it| it.get())).id(channel.map_or(0, |it| it.get()))
        .id(it.member.as_ref().and_then(|it| it.permissions).map_or(0, |it| it.bits())).some_text(command).some_text(component);
    assert_eq!(ask("INTERACTION_CREATE", data), (4, hash.0), "{data}");
}

#[test]
fn interactions_match_twilights() {
    let base = json!({"id": "786008729715212338", "application_id": "775799577604522054", "version": 1, "token": "A_UNIQUE_TOKEN",
        "channel_id": "645027906669510667", "locale": "en-US", "entitlements": [], "attachment_size_limit": 10485760,
        "authorizing_integration_owners": {}, "app_permissions": "442368"});
    let command = json!({"id": "771825006014889984", "name": "card", "type": 1, "options": [{"type": 3, "name": "name", "value": "The \"Gitrog\""}]});
    let mut typing = command.clone();
    typing["options"][0]["focused"] = json!(true);
    let button = json!({"component_type": 2, "custom_id": "click\u{e9}"});
    let form = json!({"custom_id": "feedback", "components": []});
    for (kind, data) in [(2, command), (4, typing), (3, button), (5, form)] {
        let mut direct = base.clone();
        direct["type"] = json!(kind);
        direct["data"] = data;
        if kind == 3 {
            direct["message"] = message();
        }
        let mut in_server = direct.clone();
        direct["user"] = user("53908232506183680");
        check_interaction(&direct);
        in_server["guild_id"] = json!("290926798626357999");
        in_server["member"] = member();
        in_server["member"]["user"] = user("53908232506183681");
        check_interaction(&in_server);
    }
}

/// Other events, and ones that lack a field or have a wrong one, stay as they came.
#[test]
fn others_stay_raw() {
    assert_eq!(ask("TYPING_START", &message()), (0, 2));
    assert_eq!(ask("MESSAGE_CREATE", &json!(null)), (0, 2));
    for field in ["id", "channel_id", "author", "content"] {
        for wrong in [None, Some(json!(null)), Some(json!(7)), Some(json!([]))] {
            let mut data = message();
            match wrong {
                None => drop(data.as_object_mut().unwrap().remove(field)),
                Some(it) => data[field] = it,
            }
            assert_eq!(ask("MESSAGE_CREATE", &data), (0, 2), "{field}");
        }
    }
}
