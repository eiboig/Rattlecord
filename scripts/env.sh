# Where the toolchain is. MODULE.bazel names the same place, so keep them together.
toolchain=${RATTLECORD_TOOLCHAIN:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)/toolchain}
rattle=$toolchain/rattle/rattle
