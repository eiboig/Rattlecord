#!/bin/bash
# Gets the pinned Rattle and Bazel into ../toolchain, and builds Rattle's compiler.
#
#   scripts/toolchain.sh antt    only the proof checker: about 20 minutes on 4 cores
#   scripts/toolchain.sh         all of it: about 5 hours on 4 cores with 15 GiB of memory. Rattle's own advice is 32 GiB
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/env.sh"
commit=$(cat "$here/../RATTLE_COMMIT")
bazel_sum=7f775b54bbec487efaf0f49ccda1d2ed02cd34f582edfdd6aeeec76e39ef585c

mkdir -p "$toolchain/bin"
if [ ! -d "$toolchain/rattle" ]; then
  git init -q "$toolchain/rattle"
  git -C "$toolchain/rattle" fetch -q --depth 1 https://github.com/anthropics/rattle.git "$commit"
  git -C "$toolchain/rattle" checkout -q FETCH_HEAD
fi
[ "$(git -C "$toolchain/rattle" rev-parse HEAD)" = "$commit" ] || { echo "error: $toolchain/rattle isn't at the pinned commit" >&2; exit 1; }

(cd "$rattle/../antt" && rustup target add x86_64-unknown-linux-musl)
cd "$rattle"
if [ "${1:-}" = antt ]; then
  (source bootstrap/steps.sh; build_antt)
  exit
fi

if [ ! -x "$toolchain/bin/bazel" ]; then
  curl -fsSL -o "$toolchain/bin/bazel" "https://github.com/bazelbuild/bazel/releases/download/$(cat "$here/../.bazelversion")/bazel-$(cat "$here/../.bazelversion")-linux-x86_64"
  echo "$bazel_sum  $toolchain/bin/bazel" | sha256sum --check --quiet
  chmod +x "$toolchain/bin/bazel"
fi
[ -x build/rattle ] || ./bootstrap.sh
