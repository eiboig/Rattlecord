#!/bin/bash
# Checks each crate's specs/ and lemmas/ with AnTT alone, which needs only stage 0 of the toolchain.
#
# This proves the theorems about the specifications. It says nothing of the code in src/, which only
# `bazel build //...` verifies. The compiler would generate the types that specs import, so stand-ins/
# has them by hand.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source "$here/env.sh"
antt=$rattle/build/cargo/release/antt
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
export ANTT_CACHE_DIR=${ANTT_CACHE_DIR:-$toolchain/lemma-cache}

# project FOLDER NAME [MOUNT PATH]...
project() {
  local folder=$1 name=$2 mounts
  mounts="\"std\": \"$rattle/../antt/lib\", \"native\": \"$rattle/../antt/lib/native\""
  shift 2
  while (($#)); do mounts+=", \"$1\": \"$2\""; shift 2; done
  mkdir -p "$folder"
  echo "{\"name\": \"$name\", \"mounts\": {$mounts}, \"native-extensions\": [\"nat\"]}" > "$folder/antt-project.json"
}

mkdir -p "$work"/{prelude,core}/src "$work"/core/src/{Numbers,Text,Lemmas/Numbers}
project "$work/prelude" prelude
mkdir -p "$work/ownership/src"
project "$work/ownership" ownership
echo 'pub mod References' > "$work/ownership/src/Lib.antt"
cp "$here/stand-ins/References.antt" "$work/ownership/src/"
echo 'pub mod Prelude' > "$work/prelude/src/Lib.antt"
cp "$here/stand-ins/Prelude.antt" "$work/prelude/src/"
integers=(RattleIntegers "$rattle/logic/semantics/integers" RattleLanguage "$rattle/logic/semantics/language" RattleGenerated "$work/prelude" RattleOwnership "$work/ownership")

# The few modules of core's specs that ours use, as they are.
project "$work/core" core "${integers[@]}" Rattle.core.specs "$work/core"
printf 'pub mod %s\n' Numbers Text Lemmas > "$work/core/src/Lib.antt"
echo 'pub mod Decimal' | tee "$work/core/src/Numbers.antt" > "$work/core/src/Lemmas/Numbers.antt"
echo 'pub mod Char' > "$work/core/src/Text.antt"
echo 'pub mod Numbers' > "$work/core/src/Lemmas.antt"
for file in Numbers/Decimal Text/Char Lemmas/Numbers/Decimal; do
  cp "$rattle/library/core/specs/$file.antt" "$work/core/src/$file.antt"
done

for lemmas in "$here"/../core/*/lemmas; do
  crate=$(basename "$(dirname "$lemmas")")
  types=()
  if [ -f "$here/stand-ins/$crate.antt" ]; then
    project "$work/$crate-types" "${crate}_types"
    mkdir "$work/$crate-types/src"
    cp "$here/stand-ins/$crate.antt" "$work/$crate-types/src/Lib.antt"
    types=("Rattle.$crate.types" "$work/$crate-types")
  fi
  uses=("${integers[@]}" Rattle.core.specs "$work/core" "${types[@]}")
  # slash builds on json, which comes before it.
  if [ "$crate" = slash ]; then uses+=(Rattle.json.specs "$work/json" Rattle.json.types "$work/json-types"); fi
  # The crate's rule has lemmas/ as specs/Lemmas/ too.
  project "$work/$crate" "${crate}_specs" "${uses[@]}" "Rattle.$crate.specs" "$work/$crate"
  cp -r "$lemmas/../specs" "$work/$crate/src"
  cp -r "$lemmas" "$work/$crate/src/Lemmas"
  echo "$crate"
  (cd "$work/$crate" && "$antt" check ${NO_CACHE:+--no-cache} src 2>&1) | grep -E '^src/|^  ' || { echo "error: $crate failed" >&2; exit 1; }
  (cd "$work/$crate" && "$antt" check src > /dev/null 2>&1)
done
