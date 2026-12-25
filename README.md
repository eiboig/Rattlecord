# Rattlecord

A Discord library for x86-64 Linux, whose core logic is written in [Rattle](https://github.com/anthropics/rattle), so that the parts that usually break a bot can come with a proof.

> [!WARNING]
> This is early work. The Rattle code compiles and passes its tests, and the theorems about the specifications are checked. **The Rattle code itself has not been verified yet**, so don't rely on it. See [Status](#status).

## How it works

Two programs talk over a pipe. Rattle has no TLS, and calling another language would weaken its proofs.

- **The edge** (`edge/`, in Rust) holds the connection to Discord, sends HTTP requests and reads the clock. It moves bytes, and it makes no decisions.
- **The core** (`core/`, in Rattle) reads events, checks permissions, keeps to the rate limits and runs your bot. It never sees the bot's token.

[docs/PROTOCOL.md](docs/PROTOCOL.md) describes the pipe. Any language can sit on either side of it.

## Status

| Part | Code | Specification and its theorems | Code proved to meet it |
|---|---|---|---|
| Snowflake IDs | tested, matches Twilight | checked: IDs survive printing and parsing, no two IDs share a text, and a larger ID is never earlier | not yet |
| Permissions | tested, matches Twilight | checked: owners and administrators have everything, a member's own allow wins, and without View Channel nothing is left | not yet |
| Rate limits | runs in the ping bot, with no tests of its own | checked: at most 50 requests start in any one second. The rules for one bucket are stated, with no theorem yet | not yet |
| Pipe frames | runs in the ping bot and the probe | checked: decoding an encoded frame gives the same frame | not yet |
| JSON | runs in the ping bot, with no tests of its own | none yet | not yet |
| `examples/ping_bot` | answers `!ping` through the edge, against a stand-in for Discord | none | not yet |
| Edge | tested against a stand-in for Discord, and never against the real one | not applicable, since it is Rust | never |

These tests ran on executables from the bootstrap's first compiler, linked with `--unproved`. `bazel build` has not run yet.

## Building

Rattle has no releases, so its compiler has to be built from source once. `RATTLE_COMMIT` pins the version.

```sh
scripts/toolchain.sh antt     # only the proof checker, about 20 minutes
scripts/check-lemmas.sh       # checks the theorems above

scripts/toolchain.sh          # the whole compiler. Rattle asks for 32 GiB of memory and hours of time
bazel build //...             # verifies the Rattle code
```

The edge needs only Rust.

```sh
cd edge && cargo test                              # with a small core in Rust
RATTLECORD_CORE=/path/to/ping_bot cargo test       # with the Rattle one
DISCORD_TOKEN=... cargo run --release --bin rattlecord-edge -- ../bazel-bin/examples/ping_bot/ping_bot
```

The ping bot needs the Message Content intent, which you turn on in Discord's developer portal.

`oracle/` compares the core with [Twilight](https://github.com/twilight-rs/twilight) on tens of thousands of random cases, once the probe is built.

```sh
cd oracle && RATTLECORD_PROBE=$PWD/../bazel-bin/oracle/probe/probe cargo test
```

## What a proof won't cover

- The edge, Discord itself, and Rattle's own [trusted base and known holes](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md). Rattle is an unmaintained research preview, which its authors say not to use in production.
- Running out of memory or stack. Frames are limited to 16 MiB and JSON to 64 levels for that reason.
- Whether a specification says the right thing. They are short, so please read them: `core/*/specs/Lib.antt`.
