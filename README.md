# Rattlecord

A Discord library for x86-64 Linux, whose core logic is written in [Rattle](https://github.com/anthropics/rattle), so that the parts that usually break a bot can come with a proof.

By [eiboig](https://github.com/eiboig).

> [!WARNING]
> This is early work. The core is proved to keep its contracts, and sending messages and registering commands work on the real Discord. Receiving events and answering a command have only run against a stand-in. See [Status](#status).

## How it works

Two programs talk over a pipe. Rattle has no TLS, and calling another language would weaken its proofs.

- **The edge** (`edge/`, in Rust) holds the connection to Discord, sends HTTP requests and reads the clock. It moves bytes, and it makes no decisions.
- **The core** (`core/`, in Rattle) reads events, checks permissions, keeps to the rate limits and runs your bot. It never sees the bot's token.

[docs/PROTOCOL.md](docs/PROTOCOL.md) describes the pipe. Any language can sit on either side of it.

## Run the example

You need a bot token from Discord's [developer portal](https://discord.com/developers/applications), and the bot has to be in one of your servers with the `applications.commands` scope.

Download the programs from [Releases](https://github.com/eiboig/Rattlecord/releases) and unpack them. Then `/ping` and `/echo` work with the command below.

> [!CAUTION]
> Use a new bot for this. When the example starts, its two commands **replace all global commands** that the bot has.

```sh
DISCORD_TOKEN=... ./rattlecord-edge ./slash_bot
```

There is a container image too, which `scripts/package.sh` builds: `docker run --rm -e DISCORD_TOKEN rattlecord:0.1.0`.

| Variable | Meaning |
|---|---|
| `DISCORD_TOKEN` | The bot's token. The edge keeps it, and your bot never sees it. |
| `DISCORD_INTENTS` | Which events Discord sends, as [a number](https://discord.com/developers/docs/events/gateway#gateway-intents). The default is 1, for servers and slash commands. The ping bot reads messages, so it needs 33281, and the Message Content intent turned on in the portal. |
| `RUST_LOG` | What the edge logs, such as `info` |

## Write a bot

Rattle's syntax is close to Rust's, so a bot looks like this:

```rust
let mut client = Client::new();
loop {
    match client.wait() {
        Incoming::Event { name, data } => {
            let Some(event) = json::parse(&data) else { continue };
            match events::read(&name, &event) {
                Event::Ready(it) => { client.set_commands(it.application, &slash::commands(&my_commands())); }
                Event::InteractionCreate(it) => { client.reply(it.id, &it.token, &slash::reply(b"pong", false)); }
                _ => {}
            }
        }
        Incoming::Answer { id, status, body } => { /* what Discord said to a request */ }
        Incoming::Stopped => return 0,
        Incoming::Failed => return 1,
    }
}
```

Copy `examples/slash_bot`, which is a whole one, to a new folder in `examples/`, and build it with `bazel build //examples/your_bot`. To ship it, put it in place of the example: `FROM rattlecord:0.1.0`, and then `COPY your_bot /core`.

| Crate | What it is for |
|---|---|
| `client` | Waits for events, and sends requests when the rate limits allow. `send` makes any request that has no function of its own. |
| `slash` | Declares commands, reads their options, and makes answers. An answer notifies nobody, whatever mentions are in its text. |
| `events` | Events as types. Any other event is still there as JSON. |
| `json` | Reads and writes JSON |
| `permissions`, `snowflake` | Works out permissions, and reads and writes IDs |

## Status

`bazel build //...` passes, so Rattle has proved every crate here to keep its contracts. No crate is marked unproved.

| Part | Proved of the code | Theorems about the specification | Tests |
|---|---|---|---|
| Snowflake IDs | `parse` gives an ID for exactly the texts that `print` writes, and `created_at` is right | IDs survive printing and parsing, no two IDs share a text, and a larger ID is never earlier | matches Twilight |
| Permissions | computes exactly what the specification says | owners and administrators have everything, a member's own allow wins, and without View Channel nothing is left | matches Twilight |
| Rate limits | each step does what the specification says, and a request starts only if both limits count it | at most 50 requests start in any one second, and a bucket's window never has more than its limit | no 429 in a flood, against a stand-in that enforces limits, nor for 40 messages in 5 channels of the real Discord |
| Pipe frames | `encode` and `decode` follow the format, and never read past the buffer | decoding an encoded frame gives the same frame | in the ping bot and the probe |
| JSON | `parse` and `write` compute exactly what the specification says, and never panic. **Not** that they always end | `parse` takes exactly the texts of [the grammar](core/json/specs/Grammar.antt) with at most 64 levels, and gives the value that they spell. What `write` writes reads back as the same value. A number's and a string's own characters are defined by the reader's rules, not by separate ones | matches `serde_json` |
| Typed events | `READY`, `GUILD_CREATE`, `MESSAGE_CREATE` and `INTERACTION_CREATE`: each field is the one at its place in the JSON, and an event stays raw only if its name is another or a needed field is missing | none | matches Twilight, on events in the documented shapes |
| Slash commands | each body is the JSON of the value in the specification, and `option` finds the right one | every body reads back as that value, whatever the texts in it | through the edge |
| Client | a request starts only as the rate limits say, and a token can't lead to another path. **Not** that it takes frames apart rightly, or that each request is sent once | none | through the edge, with retries after a 429 |
| Example bots | no overflow and no index out of bounds, on any input | none | through the edge, against a stand-in for Discord |
| Edge | nothing, since it is Rust | | against a stand-in for Discord |

## Building

Rattle has no releases, so its compiler has to be built from source once. `RATTLE_COMMIT` pins the version.

```sh
scripts/toolchain.sh antt     # only the proof checker, about 20 minutes
scripts/check-lemmas.sh       # checks the theorems above

scripts/toolchain.sh          # the whole compiler: about 5 hours on 4 cores with 15 GiB of memory
bazel build //...             # verifies the Rattle code
```

`scripts/test.sh` verifies everything and runs all tests, and `scripts/package.sh` puts the programs and the image together. The edge alone needs only Rust: `cd edge && cargo test`.

`oracle/` compares the core with [Twilight](https://github.com/twilight-rs/twilight), and its JSON reader with `serde_json`. Most tests use tens of thousands of random cases, and those of the typed events a few written ones.

## What is missing

- One shard only, so a bot can be in at most 2,500 servers.
- Roles, channels and most events have no types yet.
- Files, voice, autocomplete, buttons and forms have no helpers. A bot can still answer them with its own JSON.
- Routes that share one of Discord's buckets are counted apart, so they can meet a 429. The client then waits and sends again.

## What a proof won't cover

- The edge, Discord itself, and Rattle's own [trusted base and known holes](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md). Rattle is an unmaintained research preview, which its authors say not to use in production.
- Running out of memory or stack. Frames are limited to 16 MiB and JSON to 64 levels for that reason.
- Whether a specification says the right thing. They are short, so please read them: `core/*/specs/Lib.antt`, and for JSON `core/json/specs/Grammar.antt`.

## License

Copyright 2026 eiboig, under [Apache-2.0](LICENSE). Anyone may use, change and sell it, as long as they keep the license and [NOTICE](NOTICE), and say what they changed. Unless you say otherwise, what you contribute is under the same license.
