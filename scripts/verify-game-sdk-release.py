"""Verify release candidates against their inventories before distribution."""
import argparse
import hashlib
import json
import re
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree
from zipfile import ZipFile


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_nuget(candidate, version, source):
    with ZipFile(BytesIO(candidate.read(f"Gua.GameBuild.{version}.nupkg"))) as pkg, ZipFile(
        BytesIO(candidate.read(f"gua-game-build-dotnet-win-x64-{version}.zip"))
    ) as sdk:
        metadata = ElementTree.fromstring(pkg.read("Gua.GameBuild.nuspec")).find("{*}metadata")
        require(metadata.findtext("{*}id") == "Gua.GameBuild" and metadata.findtext("{*}version") == version, "Wrong NuGet identity")
        groups = metadata.findall("{*}dependencies/{*}group")
        deps = metadata.findall(".//{*}dependency")
        require(len(groups) == 1 and groups[0].get("targetFramework") == "net10.0" and
                len(deps) == 1 and deps[0] in list(groups[0]) and deps[0].attrib == {"id": "Gua.Runtime", "version": f"[{version}]"}, "Wrong runtime dependency")
        pkg.read("buildTransitive/Gua.GameBuild.targets")
        required = {"Gua.GameBuild.targets", "godot/GuaGodotRuntime.cs", "tools/Gua.GameBuild.dll",
                    "tools/Gua.GameBuild.runtimeconfig.json", "tools/Gua.GameBuild.deps.json",
                    "tools/GameGuard.cs.txt", "tools/GodotGameGuard.cs.txt"}
        for mode, ceiling in [("off", "none"), ("testing", "debug"), ("player", "player")]:
            manifest = json.loads(sdk.read(f"{mode}/gua-build-manifest.json"))
            build = manifest["build"]
            require(build["sourceCommit"] == source and build["remotePermissionCeiling"] == ceiling and
                    build["remoteEnabled"] is (mode != "off"), f"Wrong {mode} inputs")
            required.update(f"{mode}/{name}" for name in ["gua.dll", "gua_runtime.dll", "gua-build-manifest.json"])
        names = {n for n in sdk.namelist() if not n.endswith("/")}
        require(required <= names, "Missing SDK inputs")
        prefix = "game-build/win-x64/"
        require({n[len(prefix):] for n in pkg.namelist() if n.startswith(prefix)} == names, "NuGet payload mismatch")
        for name in names:
            require(pkg.read(prefix + name) == sdk.read(name), f"Different packaged input: {name}")


def verify(directory, version, source):
    require(re.fullmatch(r"\d+\.\d+\.\d+(?:-[\w.-]+)?", version) and re.fullmatch("[0-9a-f]{40}", source), "Invalid release identity")
    checks = []
    for platform in ["desktop", "linux"]:
        desktop = platform == "desktop"
        path = directory / f"gua-game-sdk-candidate-{platform}-v{version}.zip"
        with ZipFile(path) as archive:
            inventory = "game-sdk-delivery.json" if desktop else "game-sdk-delivery-linux.json"
            doc = json.loads(archive.read(inventory))
            require(doc["schemaVersion"] == 1 and doc["producerCommit"] == doc["nativeSourceCommit"] == source and
                    doc["producerHasUncommittedChanges"] is False, "Mixed or dirty SDK source")
            if desktop:
                require(doc["version"] == doc["runtimePackageVersion"] == version, "Wrong SDK version")
                expected = {"LICENSE", f"Gua.GameBuild.{version}.nupkg", f"com.link1345.gua-game-build-win-x64-{version}.tgz"}
                expected.update(f"gua-game-build-{kind}-{version}.zip" for kind in ["cpp-win-x64", "dotnet-win-x64", "godot-windows"])
            else:
                expected = {f"gua-game-build-godot-linux-x64-{version}.zip"}
            require(sorted(archive.namelist()) == sorted(expected | {inventory}) and
                    sorted(row["path"] for row in doc["files"]) == sorted(expected), "Incomplete or duplicate SDK inventory")
            for row in doc["files"]:
                data = archive.read(row["path"])
                require(len(data) == row["bytes"] and hashlib.sha256(data).hexdigest() == row["sha256"], "SDK digest mismatch")
            if desktop:
                verify_nuget(archive, version, source)
        checks.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}")
    return "\n".join(checks) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("version")
    parser.add_argument("source")
    args = parser.parse_args()
    print(verify(args.directory, args.version, args.source), end="")
