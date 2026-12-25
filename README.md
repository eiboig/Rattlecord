# Rattlecord

A Discord library for x86-64 Linux, whose core logic is written in [Rattle](https://github.com/anthropics/rattle), so that the parts that usually break a bot can come with a proof.

> [!WARNING]
> This is early work. The core is proved to keep its contracts, but the whole has only run against a stand-in for Discord, never the real one. See [Status](#status).

## How it works

Two programs talk over a pipe. Rattle has no TLS, and calling another language would weaken its proofs.

- **The edge** (`edge/`, in Rust) holds the connection to Discord, sends HTTP requests and reads the clock. It moves bytes, and it makes no decisions.
- **The core** (`core/`, in Rattle) reads events, checks permissions, keeps to the rate limits and runs your bot. It never sees the bot's token.

[docs/PROTOCOL.md](docs/PROTOCOL.md) describes the pipe. Any language can sit on either side of it.

## Status

`bazel build //...` passes, so Rattle has proved every crate here to keep its contracts. No crate is marked unproved.

| Part | Proved of the code | Theorems about the specification | Tests |
|---|---|---|---|
| Snowflake IDs | `parse` gives an ID for exactly the texts that `print` writes, and `created_at` is right | IDs survive printing and parsing, no two IDs share a text, and a larger ID is never earlier | matches Twilight |
| Permissions | computes exactly what the specification says | owners and administrators have everything, a member's own allow wins, and without View Channel nothing is left | matches Twilight |
| Rate limits | each step does what the specification says | at most 50 requests start in any one second. There is no theorem yet for a whole window of one bucket | only in the ping bot |
| Pipe frames | `encode` and `decode` follow the format, and never read past the buffer | decoding an encoded frame gives the same frame | in the ping bot and the probe |
| JSON | `parse` computes exactly what the specification says, and never panics. **Not** that it always ends, nor anything about what `write_text` writes | `parse` takes exactly the texts of [the grammar](core/json/specs/Grammar.antt) with at most 64 levels, and gives the value that they spell. A number's and a string's own characters are defined by the reader's rules, not by separate ones | matches `serde_json` |
| Typed events | `READY`, `GUILD_CREATE`, `MESSAGE_CREATE` and `INTERACTION_CREATE`: each field is the one at its place in the JSON, and an event stays raw only if its name is another or a needed field is missing | none | matches Twilight, on events in the documented shapes |
| `examples/ping_bot` | no overflow and no index out of bounds, on any input | none | answers `!ping` through the edge, against a stand-in for Discord |
| Edge | nothing, since it is Rust | | against a stand-in for Discord |

## Building

Rattle has no releases, so its compiler has to be built from source once. `RATTLE_COMMIT` pins the version.

```sh
scripts/toolchain.sh antt     # only the proof checker, about 20 minutes
scripts/check-lemmas.sh       # checks the theorems above

scripts/toolchain.sh          # the whole compiler: about 5 hours on 4 cores with 15 GiB of memory
bazel build //...             # verifies the Rattle code
```

The edge needs only Rust.

```sh
cd edge && cargo test                              # with a small core in Rust
RATTLECORD_CORE=/path/to/ping_bot cargo test       # with the Rattle one
DISCORD_TOKEN=... cargo run --release --bin rattlecord-edge -- ../bazel-bin/examples/ping_bot/ping_bot
```

The ping bot needs the Message Content intent, which you turn on in Discord's developer portal.

`oracle/` compares the core with [Twilight](https://github.com/twilight-rs/twilight), and its JSON reader with `serde_json`, once the probe is built. Most tests use tens of thousands of random cases, and those of the typed events a few written ones.

```sh
cd oracle && RATTLECORD_PROBE=$PWD/../bazel-bin/oracle/probe/probe cargo test
```

## What a proof won't cover

- The edge, Discord itself, and Rattle's own [trusted base and known holes](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md). Rattle is an unmaintained research preview, which its authors say not to use in production.
- Running out of memory or stack. Frames are limited to 16 MiB and JSON to 64 levels for that reason.
- Whether a specification says the right thing. They are short, so please read them: `core/*/specs/Lib.antt`, and for JSON `core/json/specs/Grammar.antt`.
