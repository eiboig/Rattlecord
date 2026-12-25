"""Prints the licenses of all that the released programs contain: Rattle's library and the edge's crates."""

import json
import pathlib
import subprocess
import sys

rattle, edge = map(pathlib.Path, sys.argv[1:])
print(f"Rattle's library\n\n{(rattle / 'LICENSE').read_text()}\n{(rattle / 'NOTICE').read_text()}")
target = "x86_64-unknown-linux-musl"
metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version=1", "--filter-platform", target], cwd=edge))
used = subprocess.check_output(["cargo", "tree", "--locked", "--target", target, "--edges=normal", "--prefix=none", "--format={p}"], cwd=edge, text=True)
used = {tuple(line.split()[:2]) for line in used.splitlines() if line}
for package in sorted(metadata["packages"], key=lambda it: it["name"]):
    if (package["name"], "v" + package["version"]) not in used or not package["source"]:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    print(f"\n{'=' * 80}\n{package['name']} {package['version']}: {package['license']}\n")
    files = [it for it in sorted(folder.iterdir()) if it.is_file() and it.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))]
    for file in files:
        print(file.read_text(errors="replace"))
