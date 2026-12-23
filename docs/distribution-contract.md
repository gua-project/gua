# Distribution contract for external consumers

## 外部プロジェクトから使う

Gua のソースを用意せず、パッケージからネイティブライブラリ、スキーマ、オフライン Viewer を使うときの契約です。
パッケージの版、ソースのコミット、配布ファイルのハッシュを固定します。RID は、たとえば `win-x64` のように OS と CPU に合うファイルを選ぶ識別子です。

1. 対象のパッケージだけでライブラリを読み込み、スキーマ検証と Trace のレポート出力を確認します。埋め込まれたスキーマは [GuaDistribution.ReadSchema / ValidateJson](../bindings/dotnet/src/Gua.Testing/GuaDistribution.cs) から使えます。
2. エンジン内で操作する用途では、対象の配布物でエンジンを起動し、接続して、同じ要求 ID の操作完了と期待する状態を確かめます。

[verify-distribution-consumer.ps1](../scripts/verify-distribution-consumer.ps1) は、分離したパッケージの配布元とキャッシュを使い、アーカイブと .NET Tool を検証します。実行には対象パッケージの配布元と完全なコミット ID が必要です。ネイティブの準備は [ツールチェーン](native-toolchains.md) を参照してください。

以下の表は必要な確認を示しています。実行済みの組み合わせ、対象コミット、未実施の確認は [配布・Spatial の検証記録](remaining-route-acceptance.md#current-acceptance-status) にあります。公開する版や公開先は、配布物の検証とは別に決めます。

This contract supports a separate consumer through packages and artifacts. Gua
does not reference Playtest or build its product. A consumer must pin the package
version, full source commit and artifact hashes; runtime startup never retrieves
the latest schemas or rebuilds the Viewer.

## Artifact acceptance and separate publication

`0.0.0-ci` is the existing private CI candidate identifier. It is meaningful only
with a full commit and SHA-256 manifest, and must never be uploaded as a public
release. Existing source defaults and GitHub releases do not
select the next release version or channel. No tag or publication is needed to
run artifact acceptance. Issue #129 is judged against actual artifacts built
from an identified target commit/version, including retained hashes and evidence
for each declared execution route. The existing commit-pinned `0.0.0-ci`
candidate can identify that validation target; it does not select a new public
release version. Public version/channel selection and publication are separate
future operations, not prerequisites for #129 closure. If publication is later
authorized, repeat acceptance on the actual published packages and archives.
A locally staged addon alone does not prove the contents of an archive.

## Package and resource APIs

| Consumer need | Distribution/API | Acceptance |
| --- | --- | --- |
| Native C ABI / managed context | `Gua.Core`, `Gua.Runtime`, `runtimes/<rid>/native` | Load both native libraries from restored packages; verify `buildId` equals the source commit |
| Shared desktop test library | `Gua.Testing`, `gua-testing-<rid>-v<version>.zip` | Match ABI v1, native build identity, Core bytes, Testing hash and LodePNG notice. Run both consumers from an external directory. |
| Protocol schemas | `Gua.Testing`, `schemas/*.schema.json` and `schemas/trace-observe-semantics.mjs` | All source schemas ship unchanged; `GuaDistribution.SchemaNames` and `ReadSchema` expose embedded JSON schemas |
| Static offline validation | `GuaDistribution.ValidateJson` | Embedded registry resolves package-local references; missing references fail locally; no native library, engine, network or Codex is required |
| Trace read and generated Viewer | `GuaTraceReader.Read`, `GuaTraceReport.WriteHtml` | Read the Trace and emit self-contained HTML from the embedded Inspector React bundle; no Node/Bun/web build is needed by the consumer |
| Viewer identity/notices | `GuaDistribution.ViewerMetadata`, `ViewerLicenses`, `License`; `trace/version.json`, `Viewer.LICENSES.txt`, `LICENSE` | Bundle hash/source commit plus React, React DOM and Scheduler MIT notices |
| Recording / engine clients | `Gua.Testing.Recording`, `Gua.Testing.Godot`, `Gua.Testing.Unity`, `Gua.Testing.Stride` | Exact package references restore together in the external consumer. Engine execution remains a separate test. |

JSON Schema validation checks structure, not Recording replay timing, secret
resolution, cross-event Trace semantics or host feature support. Use the existing
Recording and Trace readers for their semantic checks and the packaged
`trace-observe-semantics.mjs` where the Observe contract requires it.
`GuaDistribution.ObserveSemanticsScript` exposes that exact embedded helper for
an external archive without locating a Gua checkout.

## Shared Testing SDK

The [Testing ABI](../protocol/specs/testing-abi-v1.md) is for desktop test
processes. Build the SDK from a remote-enabled development Release configuration
with `GUA_BUILD_TESTING_SDK=ON` and `GUA_TESTING_PNG=ON`. Use the source commit
as `GUA_BUILD_ID` and the same version and commit for every platform. The PNG
codec is pinned by revision and archive digest and compiled into Testing only.
The game SDK and shipping runtime have independent dependencies.

Run the following on each target RID from a completed build. Set `$build`,
`$rid` and `$version` to match that build. Use fresh staging directories.

```powershell
$native = "artifacts/native/$rid"
scripts/stage-remote-build.ps1 -BuildDirectory $build -OutputDirectory $native -Flavor development -Remote on
scripts/stage-testing-sdk.ps1 -BuildDirectory $build -NativeDirectory $native -Rid $rid -ArchivePath "artifacts/gua-testing-$rid-v$version.zip"
```

Collect all four native directories under `artifacts/native` and their SDK
archives under `artifacts`. Extract and verify the SDKs before packing.

```powershell
scripts/verify-testing-sdk.ps1 -ArchiveDirectory artifacts -SdkRoot artifacts/testing-sdk -NativeAssetsRoot artifacts/native -Version $version
```

Use absolute paths to `artifacts/native` and `artifacts/testing-sdk` for
`GuaNativeAssetsRoot` and `GuaTestingSdkRoot` when
[packing the packages](../README.md#net-testing). Run
`scripts/verify-dotnet-native-packages.ps1` against the resulting feed and
run the following on each target platform with CMake, Python 3, PowerShell
and .NET 10 available.

```powershell
scripts/test-testing-sdk.ps1 -ArchiveDirectory artifacts -PackageDirectory artifacts/packages -Version $version -Rid $rid
```

Only the separate host comes from a source build. The CMake client resolves
the installed package, and the C# client restores the candidate packages with
an isolated cache. They test request completion and exchange Trace, Recording
and baseline artifacts. Keep the shipped `licenses/LodePNG.txt` (NuGet
`THIRD-PARTY-NOTICES.txt`) with redistributed Testing binaries.

The existing no-native consumer check removes Core, Runtime and Testing
together. It exercises the standalone schema validator, v1 file reader and
writer, managed Trace redaction and bundled report. An incompatible installed
Testing ABI is an error. Host operations, native replay and comparisons
require their binaries.

## Initial RID and route matrix

The [Stride test host](../bindings/dotnet/src/Gua.Testing.Stride/README.md) has
a Windows x64 route. Run [test-stride-package.ps1](../scripts/test-stride-package.ps1)
against the local Release feed to load [Gua.Stride](../bindings/dotnet/src/Gua.Stride/README.md)
in a separate Windows game project and exercise the packaged host with a headless
process fixture. Pass `-SamplePath` on a Direct3D 11 desktop to also run the
[counter test](../bindings/dotnet/tests/Gua.Testing.Stride.Tests/CounterTests.cs)
against the prebuilt Stride sample. The table below covers Godot and Unity.

| RID | Native load / archive / .NET Tool | Godot route | Unity route |
| --- | --- | --- | --- |
| `win-x64` | Required CI acceptance on Windows | Godot 4.7 GDScript GDExtension Debug/Release, external bridge | Unity 6000.5+ desktop Mono, Editor Play Mode / Player |
| `linux-x64` | Required CI acceptance on Ubuntu 22.04 | Same addon contract, Linux Debug/Release; rendered tests require display/Xvfb | Same Mono contract; rendered tests require display/Xvfb |
| `osx-x64` | Required CI acceptance on Intel macOS | Same addon contract, x86_64 Debug/Release | Mono Player evidence retained; native Intel Editor Play Mode **UNVERIFIED**, not executed because no Intel Mac is available |
| `osx-arm64` | Required CI acceptance on Apple Silicon macOS | Same addon contract, arm64 Debug/Release | Same Mono contract with an arm64 Editor / Player |

These are declared routes and their required verification, not an unconditional
feature claim. Package loading does not prove process launch. Process launch does
not prove bridge attachment. Attachment does not prove a particular command can
complete in that host. Inspect `get_version` / capability negotiation and test the
actual operation with correlated completion. Observe, InputAction metadata,
spatial provider binding and replay timing have independent contracts. Offline
spatial DTO validation does not bind or execute a physics provider. Engine smoke
tests on a source fixture are supporting evidence only; artifact acceptance
must use the identified addon/UPM payload in the engine fixture and verify the
actual archive composition separately. A published release is not required.

Measured route outcomes, tested commits, package/archive hashes and CI references
are retained in the [current acceptance record](remaining-route-acceptance.md#current-acceptance-status),
[Godot/Unity spatial record](spatial-acceptance-followup.md) and
[identified UPM record](distribution-route-evidence.md). Read each within its
recorded product/recipe scope; no later-source or all-feature acceptance is implied.
Native Intel macOS / Unity 6000.5.3f1 / actual UPM / Editor Play Mode remains
**UNVERIFIED** because no Intel Mac is available and the test was not executed.
M4, Rosetta and Intel Player results do not substitute for it. This limitation
does not invalidate the other measured Intel routes.

Godot C# runtime samples, Unity IL2CPP, Unity IMGUI, EditorWindow automation,
unlisted RIDs and experimental browser paths are outside this desktop acceptance.
The aggregate Godot archive also carries Web binaries; their presence alone does
not extend the four-RID desktop feature matrix.

## Dependency and license closure

The consumer restores managed dependencies once into an isolated seed cache,
copies their `.nupkg` files into a local feed, and then repeats archive restore and
Tool installation with new empty caches and only that feed. The resulting
`distribution-manifest.json` lists exact resolved package versions, SHA-256,
license expressions/files and repository commits. Retain this manifest, the
local feed, dependency license files and `project.assets.json` with external
consumer evidence. Gua is MIT; the Viewer contains React-family MIT code.
Both the extracted archive and Tool payload include a `notices/` directory with
Gua/Viewer notices, dependency license files and Microsoft runtime notices.
`JsonSchema.Net` and its transitive dependencies retain their own package
licenses. A self-contained .NET archive also includes Microsoft runtime files
and their notices. A .NET Tool requires a compatible installed .NET runtime.

Native archives contain the core/runtime libraries, not an entire operating
system. Windows MSVC builds require the matching supported x64 Visual C++
runtime (system/UCRT plus redistributable C++ runtime); Linux requires its
supported glibc/libstdc++/libgcc environment; macOS requires system libSystem and
libc++. Inspect dependency output on the actual candidate RID and preserve it.
Self-contained .NET does not remove native OS dependencies. Godot GDExtensions
embed the Gua runtime rather than depending on a sibling `gua_runtime` library;
Godot and Unity executables/licenses are supplied separately by the consumer.
Godot addon archives include the MIT notice for the pinned godot-cpp dependency
(`ba0edfed90512ec64aba51d4295a3e7e30112f86`) in `godot-cpp.LICENSE.txt`.

## Compatibility and completion gates

Previously published package names, native ABI and public managed signatures are retained.
The Value package is `gua-value-tools`. The historical naming decision and
bounded compatibility review are retained in the [1.1.0 release plan](release-1.1.0.md).
External tools that pin the strict 1.0.10 diagnostics/version schemas must
update those schemas when upgrading: added response fields fail their old
unknown-property rules. Use the schemas distributed with the selected release.
The current native version API reports `abiVersion: 1` and
`protocolSchemaVersion: "2"`; versioned descriptor structs remain additive C ABI
extensions. The external consumer asserts these values and retains
`core-version.json` / `runtime-version.json`, including actual capability lists.
Use `GuaVersion.EnsureCompatible` to check a consumer's required ABI/protocol and
capabilities before operation. Those lists describe the connected context and
must not be copied into an engine-wide support claim.
The resource API and `schemas/` package directory are additive; existing `trace/`
entries stay available. UI tree schema v2, Trace v1, Selector and InputAction
metadata schemas retain their independent versions. The Recording JSON schema
accepts v1/v2. `GuaRecordingFile` retains its UI Recording v1 reader/writer and
rejects v2; `GuaTimedSegmentImport.FromRecording` explicitly converts only
game-input v2 to an independent timed-segment v1 plan. The merged #122 contract
ships `timed-segment-v1.schema.json` and `timed-segment-result-v1.schema.json`.
`GuaTimedSegmentFile.Save/Load` round-trips a bounded plan without native code.
The external smoke retains legacy UI v1 compatibility, preserves imported
offsets/defaults and `legacy-unknown` provenance, rejects undeclared versions,
validates package-local schema references and round-trips a values-free timing
result serialization fixture through Trace. A file round trip does not execute
Replay or establish host application timing.

| Serialized contract | Read/write support at this candidate boundary |
| --- | --- |
| UI tree | v2; additive optional state fields remain omitted when unsupported |
| Trace | v1 reader/writer; unknown major versions rejected, additive fields retained |
| Recording | JSON schema v1/v2; managed UI v1 round trip and v2 rejection; explicit game-input v2 timed import |
| Timed Segment | Independent v1 plan/result schemas; managed plan import/file round trip with unknown original timing provenance and result serialization fixture; host Replay support verified separately |
| Semantic Selector | Existing `selector.schema.json` string-criterion objects; no new selector grammar |
| InputAction map | Existing v1 preserved; explicit v2 metadata map/search use their separate schemas and `semantic_game_input_metadata_v1` capability |
| Observe / Value / Spatial | Independently pinned v1/r1 schemas; execution/provider support negotiated separately |

`syntax-check.yml` runs package-only acceptance on all four real RID runners and
uploads `gua-distribution-<rid>-<commit>` evidence. No skip counts as a pass.
`nuget-publish.yml` repeats the same gate before public NuGet publication. The
GitHub release asset packer extracts and validates both actual Godot ZIPs,
including `gua_spatial.gd`, licenses and required desktop/Web binaries, before
uploading them. Composition checks do not substitute for engine execution.

Run the candidate consumer from an exact package feed:

```powershell
scripts/verify-distribution-consumer.ps1 -PackageDirectory artifacts/packages `
  -Version 0.0.0-ci -SourceCommit <full-commit> -Rid win-x64 `
  -OutputDirectory artifacts/distribution-evidence
```

| Requirement | Inspectable evidence |
| --- | --- |
| AT-BOUND-001 | Package-only consumer project; no ProjectReference, source Include or HintPath; no Gua-to-Playtest reference |
| AT-FILE-002 | Exported pinned schemas, source commit/hash manifest; offline run with native libraries removed; embedded Viewer metadata |
| AT-PACK-002 | Consumer copied outside the repository; isolated NuGet caches; local-feed-only acceptance restore; native overrides rejected |
| AT-PACK-003 | Extracted self-contained consumer ZIP and fresh installed .NET Tool run, package manifests and embedded report |

Issue closure requires exact-head required CI/audit success and a mapping of
the original #129 acceptance conditions to the identified target artifacts,
environment, assertions, results and remaining support scope. Retain package
versions, source commits, hashes, dependency/license manifests, Viewer evidence
and actual launch/attach/operation evidence for each declared RID/route; skips,
loading alone and unrelated consumer success do not satisfy those conditions.
Historical closure and execution evidence are retained in the acceptance records
linked above. Closure does not establish that every declared route passed. Public
publication is a separate operation and is not authorized by
successful artifact acceptance.
