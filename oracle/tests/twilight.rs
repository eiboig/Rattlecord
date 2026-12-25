//! Asks the Rattle probe the same questions as Twilight, and serde_json for JSON. `RATTLECORD_PROBE` names the probe's executable.
//!
//! The two differ on purpose in a few places, and each test says how it allows for that.

use std::{
    collections::HashSet,
    env,
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
};

use serde_json::Value;
use twilight_model::{
    channel::{
        ChannelType,
        permission_overwrite::{PermissionOverwrite, PermissionOverwriteType},
    },
    guild::Permissions,
    id::{Id, marker::{GenericMarker, RoleMarker}},
};
use twilight_util::{permission_calculator::PermissionCalculator, snowflake::Snowflake};

fn ask(questions: &[(u8, Vec<u8>)]) -> Vec<(u64, u64)> {
    let probe = env::var_os("RATTLECORD_PROBE").expect("set RATTLECORD_PROBE to the built probe");
    let mut child = Command::new(probe).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut input = Vec::new();
    for (kind, payload) in questions {
        input.extend((payload.len() as u32).to_be_bytes());
        input.push(*kind);
        input.extend(payload);
    }
    let writing = thread::spawn(move || stdin.write_all(&input).unwrap());
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    writing.join().unwrap();
    assert!(child.wait().unwrap().success());
    let numbers: Vec<u64> = out.as_chunks::<8>().0.iter().map(|it| u64::from_be_bytes(*it)).collect();
    assert_eq!(numbers.len(), questions.len() * 2);
    numbers.chunks(2).map(|it| (it[0], it[1])).collect()
}

fn some_ids(random: &mut fastrand::Rng) -> Vec<u64> {
    let mut ids = vec![1, 9, 10, 99, 100, 175928847299117063, 80351110224678912, 41771983423143937, u64::MAX - 1, u64::MAX];
    ids.extend((0..64).map(|shift| 1 << shift));
    ids.extend((0..20_000).map(|_| random.u64(1..) >> random.u32(..63)).filter(|it| *it > 0));
    ids
}

#[test]
fn ids_round_trip_with_twilights_times() {
    let ids = some_ids(&mut fastrand::Rng::with_seed(1));
    let answers = ask(&ids.iter().map(|it| (1, it.to_be_bytes().to_vec())).collect::<Vec<_>>());
    for (id, (again, time)) in ids.into_iter().zip(answers) {
        assert_eq!(again, id);
        let twilight: Id<GenericMarker> = Id::new(id);
        assert_eq!(time as i64, twilight.timestamp(), "{id}");
    }
}

#[test]
fn texts_parse_as_twilights() {
    let mut random = fastrand::Rng::with_seed(2);
    let mut texts: Vec<String> = some_ids(&mut random).iter().map(u64::to_string).collect();
    let odd = ["", "0", "00", "01", "+1", "-1", " 1", "1 ", "1.0", "1e3", "a", "18446744073709551616", "18446744073709551615",
        "99999999999999999999", "184467440737095516150", "1_000", "１", "\0", "/", ":"];
    texts.extend(odd.map(String::from));
    for _ in 0..20_000 {
        texts.push((0..random.usize(..24)).map(|_| *random.choice(b"0123456789999:/+ ").unwrap() as char).collect());
    }
    let answers = ask(&texts.iter().map(|it| (0, it.clone().into_bytes())).collect::<Vec<_>>());
    for (text, (is_id, id)) in texts.into_iter().zip(answers) {
        // Twilight refuses 0, and takes a plus and leading zeros. Discord writes none of these.
        let is_canonical = text == "0" || !text.starts_with(['+', '0']);
        let expected = text.parse::<u64>().ok().filter(|_| is_canonical);
        assert_eq!((is_id == 1).then_some(id), expected, "{text:?}");
        if text != "0" && is_canonical {
            assert_eq!(expected, text.parse::<Id<GenericMarker>>().ok().map(Id::get), "{text:?}");
        }
    }
}

#[test]
fn permissions_match_twilights() {
    let mut random = fastrand::Rng::with_seed(3);
    let known = Permissions::all();
    let messaging = Permissions::ATTACH_FILES | Permissions::EMBED_LINKS | Permissions::MENTION_EVERYONE | Permissions::SEND_TTS_MESSAGES;
    let few = [Permissions::VIEW_CHANNEL, Permissions::SEND_MESSAGES, Permissions::EMBED_LINKS, Permissions::ADMINISTRATOR];
    let a_set = |random: &mut fastrand::Rng| match random.u8(..4) {
        0 => Permissions::empty(),
        1 => few[random.usize(..4)],
        // Without Administrator, or most cases would be trivial.
        _ => Permissions::from_bits_truncate(random.u64(..)) - Permissions::ADMINISTRATOR | Permissions::VIEW_CHANNEL,
    };
    let (server, member) = (1u64, 2u64);
    let mut questions = Vec::new();
    let mut expected = Vec::new();
    for _ in 0..20_000 {
        let is_owner = random.u8(..20) == 0;
        let everyone = a_set(&mut random);
        let roles: Vec<(Id<RoleMarker>, Permissions)> = (0..random.u64(..4)).map(|i| (Id::new(10 + i), a_set(&mut random))).collect();
        // A channel has at most one override for each role or member. With two for @everyone, Twilight applies
        // one after the other, and the core applies them together.
        let mut seen = HashSet::new();
        let overwrites: Vec<PermissionOverwrite> = (0..random.usize(..6))
            .map(|_| {
                let is_member = random.bool();
                PermissionOverwrite {
                    allow: a_set(&mut random) - Permissions::ADMINISTRATOR,
                    deny: a_set(&mut random),
                    id: Id::new(if is_member { random.u64(2..4) } else { [1, 10, 11, 12, 13, 14][random.usize(..6)] }),
                    kind: if is_member { PermissionOverwriteType::Member } else { PermissionOverwriteType::Role },
                }
            })
            .filter(|it| seen.insert((it.kind == PermissionOverwriteType::Member, it.id.get())))
            .collect();

        let mut question = vec![u64::from(is_owner), everyone.bits(), server, member, roles.len() as u64];
        question.extend(roles.iter().flat_map(|it| [it.0.get(), it.1.bits()]));
        question.extend(overwrites.iter().flat_map(|it| {
            [u64::from(it.kind == PermissionOverwriteType::Member), it.id.get(), it.allow.bits(), it.deny.bits()]
        }));
        questions.push((2, question.into_iter().flat_map(u64::to_be_bytes).collect()));

        let calculator = PermissionCalculator::new(Id::new(server), Id::new(member), everyone, &roles)
            .owner_id(Id::new(if is_owner { member } else { 99 }));
        expected.push((calculator.root(), calculator.in_channel(ChannelType::GuildForum, &overwrites)));
    }
    // Twilight drops the permissions that mean nothing in a channel.
    let server_only = Permissions::all() - {
        let nobody = PermissionCalculator::new(Id::new(server), Id::new(member), Permissions::all() - Permissions::ADMINISTRATOR, &[]);
        nobody.in_channel(ChannelType::GuildForum, &[])
    };
    let mut compared = 0;
    for ((base, channel), (root, in_channel)) in ask(&questions).into_iter().zip(expected) {
        assert_eq!(Permissions::from_bits_truncate(base), root);
        let channel = Permissions::from_bits_truncate(channel);
        if root.contains(Permissions::ADMINISTRATOR) {
            assert_eq!((channel, in_channel), (known, known));
        } else if !in_channel.contains(Permissions::VIEW_CHANNEL) {
            // Twilight's documentation says that this gives nothing, and its code does so only for an override.
            assert!(channel.is_empty());
        } else {
            // Without Send Messages, Twilight drops those that need it, and the core leaves that to its caller.
            let ignored = if in_channel.contains(Permissions::SEND_MESSAGES) { server_only } else { server_only | messaging };
            assert_eq!(channel - ignored, in_channel - ignored);
            compared += 1;
        }
    }
    assert!(compared > 5_000, "only {compared} cases said anything");
}

fn mix(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(1_099_511_628_211))
}

/// The probe's hash of a value.
fn mix_json(hash: u64, json: &Value) -> u64 {
    let text = |hash, tag: u8, it: &str| mix(mix(mix(hash, &[tag]), it.as_bytes()), &[255]);
    match json {
        Value::Null => mix(hash, b"n"),
        Value::Bool(it) => mix(hash, if *it { b"t" } else { b"f" }),
        Value::Number(it) => text(hash, b'0', it.as_str()),
        Value::String(it) => text(hash, b'"', it),
        Value::Array(items) => mix(items.iter().fold(mix(hash, b"["), mix_json), b"]"),
        Value::Object(members) => {
            mix(members.iter().fold(mix(hash, b"{"), |hash, (name, it)| mix_json(text(hash, b':', name), it)), b"}")
        }
    }
}

const START: u64 = 14_695_981_039_346_656_037;

/// A random value's text. Names in one object differ, since serde_json keeps only the last of two.
fn some_json(random: &mut fastrand::Rng, depth: u32, out: &mut String) {
    let space = |random: &mut fastrand::Rng, out: &mut String| out.push_str([""; 5].iter().chain(&[" ", "\n\t", "\r "]).nth(random.usize(..8)).unwrap());
    space(random, out);
    match random.u8(..if depth == 0 { 5 } else { 9 }) {
        0 => out.push_str(["null", "true", "false"][random.usize(..3)]),
        1 | 2 => out.push_str(["0", "-0", "-1.5e-3", "12", "0.001", "1e+9", "7e-2", "123456789012345678901234567890"][random.usize(..8)]),
        3 | 4 => some_text(random, "", out),
        5 | 6 => {
            out.push('[');
            for i in 0..random.usize(..5) {
                if i > 0 { out.push(',') }
                some_json(random, depth - 1, out);
            }
            space(random, out);
            out.push(']');
        }
        _ => {
            out.push('{');
            for i in 0..random.usize(..5) {
                if i > 0 { out.push(',') }
                space(random, out);
                some_text(random, &i.to_string(), out);
                space(random, out);
                out.push(':');
                some_json(random, depth - 1, out);
            }
            space(random, out);
            out.push('}');
        }
    }
    space(random, out);
}

fn some_text(random: &mut fastrand::Rng, start: &str, out: &mut String) {
    out.push('"');
    out.push_str(start);
    for _ in 0..random.usize(..6) {
        out.push_str(["a", "é", "🐍", "\\n", "\\\"", "\\\\", "\\/", "\\u0000", "\\u00e9", "\\u20AC", "\\ud83d\\udc0d", "\\b\\f\\r\\t", "\u{7f}", "[{,:"][random.usize(..14)]);
    }
    out.push('"');
}

#[test]
fn json_reads_as_serdes() {
    let mut random = fastrand::Rng::with_seed(4);
    let odd = ["", " ", "nul", "nulll", "null null", "01", "-", "1.", ".5", "1e", "1e+", "+1", "-01", "[1,]", "[,1]", "[", "]", "{\"a\"}", "{\"a\":}",
        "{\"a\":1,}", "{a:1}", "\"", "\"\\", "\"\\x\"", "\"\\u12\"", "\"\\ud800\"", "\"\\udc00\"", "\"\\ud800\\u0041\"", "\"\\ud83d\\udbff\"", "\"\n\"", "\"\u{1f}\"", "'a'",
        "NaN", "Infinity", "[1 2]", "{\"a\" 1}", "\u{feff}1", "\u{a0}1", "1\0", "//\n1", "\"\\uD83D\\uDC0D\"", "\"\\u+123\""];
    let mut texts: Vec<String> = odd.map(String::from).to_vec();
    for _ in 0..20_000 {
        let mut text = String::new();
        some_json(&mut random, 4, &mut text);
        // Half of them are broken by losing, repeating or changing one character.
        if random.bool() {
            let mut chars: Vec<char> = text.chars().collect();
            let at = random.usize(..chars.len());
            match random.u8(..3) {
                0 => drop(chars.remove(at)),
                1 => chars.insert(at, chars[at]),
                _ => chars[at] = *random.choice(b"0-+.eE\"\\[]{},: untf\n").unwrap() as char,
            }
            text = chars.into_iter().collect();
        }
        texts.push(text);
    }
    let answers = ask(&texts.iter().map(|it| (3, it.clone().into_bytes())).collect::<Vec<_>>());
    let (mut good, mut bad) = (0, 0);
    for (text, (is_json, hash)) in texts.into_iter().zip(answers) {
        let expected = serde_json::from_str::<Value>(&text).ok().map(|it| mix_json(START, &it));
        assert_eq!(is_json == 1, expected.is_some(), "{text:?}");
        if expected.is_some() { good += 1 } else { bad += 1 }
        // serde_json rewrites `1E+9` as `1e+9` and `7e2` as `7e+2`, and the core keeps the text.
        let is_rewritten = text.as_bytes().windows(3).any(|it| {
            it[0].is_ascii_digit() && (it[1] == b'E' || it[1] == b'e' && it[2].is_ascii_digit())
        });
        if is_rewritten {
            continue;
        }
        assert_eq!((is_json == 1).then_some(hash), expected, "{text:?}");
    }
    assert!(good > 5_000 && bad > 2_000, "{good} good and {bad} bad");
}

#[test]
fn json_stops_at_64_levels() {
    let nested = |depth: usize| (3, ("[".repeat(depth) + &"]".repeat(depth)).into_bytes());
    let answers = ask(&[nested(1), nested(64), nested(65), nested(1_000_000), (3, vec![b'['; 1_000_000])]);
    assert_eq!(answers.iter().map(|it| it.0).collect::<Vec<_>>(), [1, 1, 0, 0, 0]);
}

#[test]
fn written_texts_read_back() {
    let mut random = fastrand::Rng::with_seed(5);
    let mut texts: Vec<String> = (0..128u8).map(|it| char::from(it).to_string()).collect();
    texts.extend((0..5_000).map(|_| (0..random.usize(..20)).map(|_| random.char(..)).collect()));
    let answers = ask(&texts.iter().map(|it| (4, it.clone().into_bytes())).collect::<Vec<_>>());
    for (text, answer) in texts.into_iter().zip(answers) {
        assert_eq!(answer, (1, mix_json(START, &Value::String(text.clone()))), "{text:?}");
    }
}
