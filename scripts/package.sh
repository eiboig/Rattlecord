#!/bin/bash
# Puts the release's files into dist/, and builds the image if Docker is there. Run scripts/test.sh first.
#
# It needs musl's C compiler: apt install musl-tools
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/env.sh"
cd "$here/.."
export PATH=$toolchain/bin:$PATH
version=$(sed -n 's/^version = "\(.*\)"/\1/p' edge/Cargo.toml | head -1)
target=x86_64-unknown-linux-musl

bazel build //examples/...
(cd edge && rustup target add $target && cargo build --release --locked --target $target)
folder=dist/rattlecord-$version-x86_64-linux
rm -rf dist
mkdir -p "$folder"
install -m 755 edge/target/$target/release/rattlecord-edge bazel-bin/examples/{ping_bot/ping_bot,slash_bot/slash_bot} "$folder"
python3 scripts/licenses.py "$toolchain/rattle" edge > "$folder/LICENSES.txt"
cp LICENSE NOTICE README.md CHANGELOG.md docs/PROTOCOL.md "$folder"
tar -C dist --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -czf "$folder.tar.gz" "$(basename "$folder")"
(cd dist && sha256sum "$(basename "$folder").tar.gz" > SHA256SUMS)
if docker info > /dev/null 2>&1; then
  docker build -q -f docker/Dockerfile -t "rattlecord:$version" "$folder"
fi
