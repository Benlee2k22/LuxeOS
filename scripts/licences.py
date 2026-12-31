"""Collects the licences of all libraries that are part of Luxe OS.

Run it after changing dependencies: python3 scripts/licences.py
Needs `cargo` and the downloaded sources of the libraries."""
import json
import pathlib
import subprocess

root = pathlib.Path(__file__).parent.parent
target = "x86_64-unknown-none"
command = ["cargo", "metadata", "--format-version", "1", "--filter-platform", target]
data = json.loads(subprocess.run(command, cwd=root, capture_output=True, check=True).stdout)
packages = {package["id"]: package for package in data["packages"]}
nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
# Follow what the programs, the kernel and the bootloader really contain.
waiting = [id for id, p in packages.items() if p["name"] in ("luxe-programs", "luxe-package-programs", "luxe-kernel", "luxe-boot")]
used = set()
while waiting:
    id = waiting.pop()
    if id in used:
        continue
    used.add(id)
    for dependency in nodes[id]["deps"]:
        if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
            waiting.append(dependency["pkg"])

texts, missing = {}, []
for id in sorted(used, key=lambda id: packages[id]["name"]):
    package = packages[id]
    is_ours = package["name"].startswith("luxe-")
    is_macro = any("proc-macro" in t["kind"] for t in package["targets"])
    if is_ours or is_macro:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    files = sorted(f for f in folder.iterdir() if f.is_file() and "LICEN" in f.name.upper())
    files = [f for f in files if "MIT" in f.name.upper()] or files
    title = f"{package['name']} {package['version']} ({package['license']})"
    if files:
        text = "\n".join(f.read_text().strip() for f in files[:1])
        texts.setdefault(text, []).append(title)
    else:
        missing.append(title)

result = [
    "Luxe OS contains these libraries. Where one offers several licences, Luxe OS uses",
    "the one that is printed here.",
]
if missing:
    result += ["", "These name their licence, but do not come with its text:", *missing]
for text, titles in texts.items():
    result += ["", "=" * 80, *titles, "=" * 80, "", text]
(root / "assets/libraries-LICENSE.txt").write_text("\n".join(result) + "\n")
print(f"{sum(map(len, texts.values()))} libraries, {len(texts)} different texts, missing: {missing}")
