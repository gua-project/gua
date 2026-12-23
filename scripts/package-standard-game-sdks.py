"""Assemble the standard engine archives from the same release's SDK inputs."""
import argparse
import hashlib
import json
import shutil
import tarfile
import tempfile
import uuid
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]


def check_delivery(directory, inventory, source, filenames):
    manifest = json.loads((directory / inventory).read_bytes())
    if manifest["producerCommit"] != source or manifest["nativeSourceCommit"] != source or manifest["producerHasUncommittedChanges"]:
        raise ValueError("Mixed or dirty SDK source")
    for name in filenames:
        matches = [entry for entry in manifest["files"] if entry["path"] == name]
        data = (directory / name).read_bytes()
        if len(matches) != 1 or matches[0]["bytes"] != len(data) or matches[0]["sha256"] != hashlib.sha256(data).hexdigest():
            raise ValueError(f"SDK inventory mismatch: {name}")


def godot(standard, windows, linux, output, stage):
    with ZipFile(standard) as archive:
        archive.extractall(stage)
    addon = stage / "addons/gua"
    backup = addon / ".standard"
    backup.mkdir()
    (backup / ".gdignore").touch()
    shutil.copyfile(addon / "gua.gdextension", backup / "descriptor.txt")
    for name in ["gua_auto_adapter.gd", "gua_observe_owner.gd", "gua_composite_ui.gd", "gua_spatial.gd", "gua_webmcp_bridge.gd"]:
        shutil.copyfile(addon / name, backup / (name + ".txt"))
    prefixes = tuple("addons/gua/" + d for d in [".variants/", ".web_variants/", ".linux_variants/", "editor/"])
    for path in [windows, linux]:
        with ZipFile(path) as archive:
            for member in archive.namelist():
                if member.startswith(prefixes):
                    destination = stage / member
                    if destination.is_file() and destination.read_bytes() != archive.read(member):
                        if destination.suffix in (".gd", ".txt", ".html") or destination.name == ".gdignore":
                            if destination.read_bytes().splitlines() == archive.read(member).splitlines() or destination.name == ".gdignore":
                                continue
                        raise ValueError(f"Conflicting provider file {member}")
                    archive.extract(member, stage)
    for script in ["plugin.gd", "export.gd"]:
        shutil.copyfile(ROOT / "bindings/godot/game-build" / script, addon / "editor" / script)
    plugin = stage / "addons/gua_game_build"
    plugin.mkdir()
    shutil.copyfile(ROOT / "bindings/godot/game-build/standard_plugin.gd", plugin / "plugin.gd")
    (plugin / "plugin.cfg").write_text('[plugin]\nname="Gua Game Build"\ndescription="Select a verified export mode"\nauthor="Gua"\nversion="1"\nscript="plugin.gd"\n')
    with ZipFile(output, "x", ZIP_DEFLATED) as archive:
        for file in sorted(stage.rglob("*")):
            if file.is_file():
                archive.write(file, file.relative_to(stage))


def constraints(meta, conditions):
    text = meta.read_text()
    if text.count("defineConstraints: []") != 1:
        raise ValueError(f"Unexpected plugin importer: {meta}")
    meta.write_text(text.replace("defineConstraints: []", "defineConstraints:\n" + "\n".join(f"  - '{flag}'" for flag in conditions)))


def unity(standard, candidate, output, stage):
    for path, sub in [(standard, "standard"), (candidate, "sdk")]:
        with tarfile.open(path) as archive:
            archive.extractall(stage / sub, filter="data")
    pkg = stage / "standard/package"
    sdk = stage / "sdk/package"
    if json.loads((pkg/"package.json").read_bytes())["version"] != json.loads((sdk/"package.json").read_bytes())["version"]:
        raise ValueError("UPM version mismatch")
    shutil.copytree(sdk / "Provider~", pkg / "Provider~")
    (pkg / "Provider~/standard-package").touch()
    constraints(pkg / "Provider~/player-policy.meta.txt", ["GUA_VERIFIED_GAME_BUILD"])
    editor = pkg / "Editor/GameBuild"
    editor.mkdir()
    for name in ["NativePolicyWriter.cs", "Gua.GameBuild.Editor.asmdef"]:
        shutil.copyfile(sdk / "Editor" / name, editor / name)
    shutil.copyfile(ROOT / "bindings/unity/game-build~/GuaGameBuildSetup.cs", editor / "GuaGameBuildSetup.cs")
    managed = pkg / "Runtime/Plugins/Managed"
    # Common dependencies and the bootstrap/TMP assemblies remain the standard
    # imports. Only the adapter and the standard development guard are exclusive.
    for meta in [managed / "Gua.Unity.dll.meta", pkg / "Editor/Gua.Unity.Editor.dll.meta",
                 *(pkg / "Runtime/Plugins/Windows/x86_64").glob("*.dll.meta")]:
        constraints(meta, ["!GUA_VERIFIED_GAME_BUILD"])
    for mode in ["off", "testing", "player"]:
        target = managed / mode
        target.mkdir()
        shutil.copyfile(sdk / "Runtime/Plugins/Managed" / mode / "Gua.Unity.dll", target / "Gua.Unity.dll")
        meta = target / "Gua.Unity.dll.meta"
        template = (sdk / "Runtime/Plugins/Managed" / mode / "Gua.Unity.dll.meta").read_text()
        meta.write_text(template.replace("  defineConstraints:", "  defineConstraints:\n  - 'GUA_VERIFIED_GAME_BUILD'"))
    for path in [editor, *editor.iterdir(), *(managed / m for m in ["off", "testing", "player"])]:
        guid = uuid.uuid5(uuid.NAMESPACE_URL, "https://gua-project.dev/upm/" + path.relative_to(pkg).as_posix()).hex
        Path(str(path) + ".meta").write_text(f"fileFormatVersion: 2\nguid: {guid}\n" + ("folderAsset: yes\n" if path.is_dir() else ""))
    with tarfile.open(output, "x:gz") as archive:
        archive.add(pkg, arcname="package")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["godot", "unity", "desktop", "linux", "output"]:
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--source", required=True)
    args = parser.parse_args()
    v = args.version
    windows = f"gua-game-build-godot-windows-{v}.zip"
    linux = f"gua-game-build-godot-linux-x64-{v}.zip"
    upm = f"com.link1345.gua-game-build-win-x64-{v}.tgz"
    check_delivery(args.desktop, "game-sdk-delivery.json", args.source, [windows, upm])
    check_delivery(args.linux, "game-sdk-delivery-linux.json", args.source, [linux])
    args.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        godot(args.godot, args.desktop / windows, args.linux / linux, args.output / args.godot.name, Path(tmp) / "godot")
        unity(args.unity, args.desktop / upm, args.output / args.unity.name, Path(tmp) / "unity")
