# 共通 Testing の導入と互換性（#162）

## 移行の基準

2026-12-13 の main `68ef242a302427a825b47b8995be7e649c3d2758` を基準にした。
#109（#169）、#122（#160）、#129・#130（#161、#163、#167、#168、#170〜173）、
#153（#165）は統合済み。#116 は利用者が解決済みとした。
#239 の Siv3D と #240 の Rust の実装はここに含めない。

| 既存契約 | 移行前の C# と C++ | 共通の判定と C++ / C# の入口 | 検証対象 |
| --- | --- | --- | --- |
| [Selector と操作](../protocol/specs/protocol.md) | C# の遅延 Locator は再解決、C++ の Query は即時取得。従来の Click はキュー投入のみ | 新しい C++ Client と C# GuaLocatorQuery。公開済みフレームの整合性、厳密な件数、操作可否を判定 | 非表示、複数一致、送信直前の変更、時間切れ |
| host completion | C# GuaActionCompletion と C++ の個別 poll | 受理と完了を別に扱い、ID、操作、対象、既知の epoch、成功と error の整合性を確認 | 別 ID、遅延、欠落、切断、再送なし、状態の再観測 |
| Snapshots | GuaSemanticSnapshots の UI と任意の World | 同じ規則で実測と保存済みの両方を正規化。ID に基づく追加・削除・変更と相対順序を分離 | 10 進数を丸めず、JSON Pointer の mask / ignore を保存前にも適用 |
| Visual | GuaVisualAssertions の PNG baseline | RGBA の全チャンネル、しきい値、マスク除外後の分母、diff を共有 | 欠落、寸法不一致、アルファ差、比率の境界 |
| [Trace](../protocol/specs/trace-v1.md) | C# の Recent / Streaming、Core の lifecycle journal | メモリ保持前の秘匿。C++ でも manifest.json と events.jsonl を保存し既存 Reader で読む | 秘匿、件数、終了状態、保存失敗、元の操作結果 |
| [Recording](../protocol/schema/recording.schema.json) | C# GuaRecordingFile / GuaReplayer の v1 UI | ファイル検証、秘密参照、逐次再生と各操作の完了 | 平文の拒否、未対応版、再生途中の中断 |
| [Timed Segment](../protocol/specs/timed-segment-v1.md) と入力 | v1 の逐次 Replay と別の起点・能力・owner | 通常の Replay から暗黙に変換しない。適用時刻を返信時刻から推定しない | owner 単位の解放と遅い結果 |
| [Spatial](spatial-transport-r1.md) と Observe | 既存 Core / Runtime と各言語のクライアント | 公開済み API と認可を維持。物理照会は Recording の操作にしない | 既存の transport、Trace と配布テスト |
| [配布](distribution-contract.md) | Gua.Core / Gua.Runtime と managed Testing | 独立したテスト用共有ライブラリ、CMake、Gua.Testing の RID 別資産 | ソースツリー外の consumer から導入 |

共通の期待値は [testing-v1.json](../protocol/fixtures/testing-v1.json) に置く。
[TestingContractTests](../bindings/dotnet/tests/Gua.Visual.Tests/TestingContractTests.cs) は移行前後の
公開 API を同じデータで実行する。実 WebSocket、ローカルの Core、ファイル単体、
配布物からの実行は別々に確認する。

## 利用するライブラリと境界

ゲーム側はこれまでどおり Core または Runtime で状態を公開し、受理した要求を処理して結果を返す。
テストプロセスには同じビルドの Core と `gua_testing` を置く。PNG のコーデックは Testing にだけ含める。
配布対象は `win-x64`、`linux-x64`、`osx-x64`、`osx-arm64` の開発用ビルド。
shipping にはこのライブラリを組み込まない。導入には
[C ABI v1 と CMake の手順](../protocol/specs/testing-abi-v1.md)と
[SDK の作成・照合手順](distribution-contract.md#shared-testing-sdk)を使う。

| 用途 | C++20 | C# |
| --- | --- | --- |
| ローカル操作 | `Client::local(context)` は既存の Core を借用する | `GuaContext` と `GuaAssertions.Query` |
| 別プロセス | `Client::loopback(port)` は 127.0.0.1 への専用 WebSocket 接続を使う | `GuaWebSocketContext` は従来の接続設定を使う。操作中は接続の世代を固定する |
| 操作・検証 | `by_id`、`by_role`、`by_text`、`locate` から `click`、`resolve` などを実行 | `GuaLocatorQuery` の非同期 API を維持。値の正規表現、テストランナー連携、待機は .NET で扱う |
| Snapshot と Visual | `snapshot`、`compare_rgba`、`compare_png` | `GuaSemanticSnapshots`、`GuaVisualAssertions` がファイルと承認を管理し、正規化・比較を ABI に委譲 |
| Trace | `Trace::begin`、`action`、`attach`、`end`、`complete` | `GuaTraceSession` の取得・保存と `GuaTraceReader` を維持。通常の秘匿処理は ABI に委譲 |
| Recording と Replay | `Recording::append` は完了済みの UI 操作を v1 に記録。`Client::replay` は v1 / v2 を逐次再生 | `GuaRecordingFile`、`GuaRecorder`、`GuaReplayer` は従来の v1 用。`GuaNativeReplay.ReplayLoopbackAsync` は共通の v1 / v2 再生を利用 |

従来の C++ `testing.hpp` のキュー投入 API はそのまま使える。
完了まで待つ場合は [testing_client.hpp](../native/gua-testing/include/gua/testing_client.hpp) を使う。
ローカルで同期呼び出しを使う間は別スレッドでホストの処理を進める。
クリックに成功しても画面遷移が完了したとは限らない。呼び出し側は遷移先を再観測する。
比較は `ok()` と `matched()` の両方を確認する。`require_success()` でも両方を検査できる。
テストプロセスが baseline を更新するのは明示的に承認したときに限る。

## #162 の受け入れ条件と検出する違反

| 段階 | 試験・経路 | 何を失敗として検出するか |
| --- | --- | --- |
| 1 契約 | [ヘッダー](../native/gua-testing/include/gua/testing.h)、[コマンドのスキーマ](../protocol/schema/testing-command-v1.schema.json)、[パッケージ側の検証](../tests/testing-consumer/Program.cs) | Selector の参照切れ、操作に必須の引数の欠落、ABI の不一致 |
| 2 ローカル | [C ABI](../native/gua-testing/tests/abi.c)、[C++ Client](../native/gua-testing/tests/client_tests.cpp)、[C# Locator](../bindings/dotnet/tests/Gua.Selector.Tests/LocatorAutoWaitTests.cs) | 結果の早期失効、誤った ID・操作・対象・epoch、成功と error の矛盾、複数一致時の投入、解決中の reset をまたぐ再送 |
| 3 別プロセス | [ホスト](../native/gua-testing/tests/testing_host.cpp)、[シナリオとホスト側件数](../native/gua-testing/tests/remote.py)、[C++](../tests/testing-consumer/consumer.cpp)、[C#](../tests/testing-consumer/Program.cs) | 受理だけでの成功、欠落・遅延・別 ID・切断・reset 後の成功、重複送信。ホストの処理件数と遷移先を確認。別 ID は実際の WebSocket 上で意図的に壊した応答を返す |
| 4 比較 | [C++](../native/gua-testing/tests/artifacts.cpp)、[C#](../bindings/dotnet/tests/Gua.Visual.Tests/TestingContractTests.cs) | baseline 欠落の誤合格、マスク漏れ、値や順序差の欠落、RGBA のしきい値と除外後の分母のずれ。共通 fixture の期待値に照合 |
| 4 Trace | [C++](../native/gua-testing/tests/trace_tests.cpp)、[C#](../bindings/dotnet/tests/Gua.Selector.Tests/TraceExternalRunnerTests.cs)、配布先の Reader | 平文の保存、親子・要求と遅延完了の誤対応、欠損の黙殺、保存失敗による主結果の上書き。ファイルを出力親に指定して書き込み失敗を再現 |
| 4 Replay | [ネイティブ](../native/gua-testing/tests/replay_tests.cpp)、[C# v1](../bindings/dotnet/tests/Gua.Visual.Tests/RecordingTests.cs)、別プロセスの `input-*` | 未対応版、機密値の平文、未許可の入力、完了確認前の次ステップ、途中終了後の解放漏れ。reset や切断後に入力が遅れて適用される場合も同じ owner の再解放を確認 |
| 5 配布 | [独立した CMake・NuGet 利用](../scripts/test-testing-sdk.ps1)、[従来の配布検証](../scripts/verify-distribution-consumer.ps1) | ソース参照への依存、SDK と NuGet の実体の差、ABI 2 の誤受理、他言語の保存物を読めない問題。ネイティブ資産をすべて外した状態でも v1 ファイル、Trace の秘匿、Reader と Viewer を検証 |

旧 C# との比較には移行前の実装に共通 fixture とテストだけを加えた結果を使う。
別 ID の検出例では受理 ID 72 に対して完了 ID 73 を返す。両言語で受理 ID 72 のまま
未確認を報告し、ホストで送信 1 回・取得 1 回を確認する。
同一 ID を再発行する試験では、クリック 2 回と、キー押下・解除の組でそれぞれ
送信 2 回・取得 1 回となり、2 回目の副作用は未確認のまま残る。
C# で最初に受付だけを行う `EnqueueClick` を使う場合は、送信 2 回・取得 0 回を確認する。
取消後も入力解除は独立した期限で試みる。録画後半の固定制約違反は最初の操作を送る前に拒否する。
[MCP で記録し Inspector が検証する v2](../packages/mcp/test/automation.test.ts) は、
再生時に確認がなければ送信せず、確認後は 3 操作と解除の完了を別々に検証する。
Trace の秘密が重なる場合は、一致範囲全体をラベル、JSON のキーと値から取り除く。
解放の要求、解放完了、切断後にホストが実行した解放は区別して記録する。

## 再検証

```powershell
cmake --preset windows-msvc-release -DGUA_BUILD_GODOT=OFF -DGUA_BUILD_EXAMPLES=OFF -DGUA_BUILD_IMGUI_EXAMPLE=OFF -DGUA_TESTING_PNG=ON
cmake --build --preset windows-msvc-release --parallel 4
ctest --test-dir build/windows-msvc-release -C Release --output-on-failure --no-tests=error
$env:GUA_NATIVE_DIR = "$PWD/build/windows-msvc-release/native/gua-core/Release"
$env:GUA_RUNTIME_NATIVE_DIR = "$PWD/build/windows-msvc-release/native/gua-runtime/Release"
bun install --frozen-lockfile
bun run --filter gui-mcp build
bun run --filter @gua/inspector build:trace
bun run --filter @gua/inspector test
foreach ($suite in 'Selector', 'Visual', 'Snapshots') {
    dotnet test "bindings/dotnet/tests/Gua.$suite.Tests/Gua.$suite.Tests.csproj" -c Release
}
```

Inspector のコード生成テストは .NET 10 で生成した C# を実行する。
`GUA_NATIVE_DIR` と `GUA_TESTING_NATIVE_DIR` が両方とも未指定なら、
CMake と C++20 コンパイラでローカル操作専用の Testing をテスト用にビルドする。

別プロセスの CTest には構成時に検出可能な Python 3 が必要。テスト一覧で
`gua-testing-remote` の有無を確認する。WSS 専用の試験には TLS 対応 Runtime と
`GUA_TEST_TLS_FIXTURE_DIR` も用意する。専用 SDK の検証は
[配布手順](distribution-contract.md#shared-testing-sdk)で両言語のクライアントをビルドし直す。
対象コミット、使用環境、実測値、未検証の範囲は #162 に対応する PR に記録する。
