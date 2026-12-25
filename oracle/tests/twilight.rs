//! Asks the Rattle probe and Twilight the same questions. `RATTLECORD_PROBE` names the probe's executable.
//!
//! The two differ on purpose in a few places, and each test says how it allows for that.

use std::{
    collections::HashSet,
    env,
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
};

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
