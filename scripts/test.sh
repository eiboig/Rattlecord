#!/bin/bash
# Verifies the Rattle code and runs every test. It needs the whole toolchain (scripts/toolchain.sh).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/env.sh"
cd "$here/.."
export PATH=$toolchain/bin:$PATH
scripts/check-lemmas.sh
bazel build //...
bots=$PWD/bazel-bin/examples
export RATTLECORD_PROBE=$PWD/bazel-bin/oracle/probe/probe
export RATTLECORD_PING_BOT=$bots/ping_bot/ping_bot RATTLECORD_SLASH_BOT=$bots/slash_bot/slash_bot
(cd edge && cargo test --locked && RATTLECORD_CORE=$RATTLECORD_PING_BOT cargo test --locked --test fake_discord)
(cd oracle && cargo test --locked)
