# Rust SDK の導入と C# 版との機能対応

[Issue #240](https://github.com/gua-project/gua/issues/240) の比較基準を
[gua の main `a361d38`](https://github.com/gua-project/gua/tree/a361d38ceee3eede5c4a2247e872ffb782611eb9)
に固定した。`Gua.Execution` は別リポジトリの
[gua-qa `d7fccb3`](https://github.com/gua-project/gua-qa/tree/d7fccb30233cd541102ed1053232bd6fcaa5be00/src/Gua.Execution)
を参照した。比較の単位は利用者が行う操作と、その結果、失敗時の挙動、保存形式とする。

## 最初のテスト

対象環境の `gua-rust-<rid>-v<version>.zip` を展開する。PR では GitHub Actions の
`gua-testing-sdk-<rid>` に C++ 用と Rust 用の ZIP が入る。Rust 用を選び、
展開先に `Cargo.toml` と `native/sdk.json` があることを確認する。
対応するツールチェーンと単体実行時の配置は [SDK 同梱の手順](../bindings/rust/README.md) に記載した。

展開先でターミナルを二つ開く。一方で `cargo run --locked --example game -- 8765` を実行する。
`READY` の後、もう一方で `cargo run --locked --features testing --example test -- 8765` を実行する。
初回はホストが `COMPLETED 1`、テストが `CONFIRMED 1` を出力する。
再試験はゲームを再起動してから行う。

`gua-sdk = { path = "../gua-sdk" }` をゲームの依存に追加する。
テスト側は `gua-sdk = { path = "../gua-sdk", features = ["testing"] }` とする。
認証通信は `network`、ローカルのスキーマ検証は `schemas`、
成果物検証と端末管理は `execution` で有効にする。共通 SDK にゲームエンジン依存はない。

## 所有権と契約

- [Core／Runtime](../bindings/rust/src/context.rs) はゲームスレッドで所有する。
  UTF-8 とバッファは呼び出し中だけ借用し、コピーした JSON は Rust 側で所有する。
  結果に付随するバイト列の参照は `Report` の寿命に従う。FFI は非公開とし、Rust のクロージャは
  ネイティブ呼び出しを抜けてから実行する。C から Rust へユーザーコードのコールバックはない。
- `Runtime` はホストの権限を適用する。`Client::local` は単独の `Context` を保持する。
  Runtime に対する Testing は実際のブリッジを通す。セッションは同時実行を拒否する。
  `Pending` は Future として待機でき、Drop 時にキャンセルしてワーカーを回収する。
  既にホストで実行中の操作は取り消せるとは限らない。
- [共通 Testing ABI](../protocol/specs/testing-abi-v1.md) に照合、操作と完了の相関、
  正規化、画像比較、記録、再生、秘匿、Trace 書き込みを集約した。
  Rust は所有権、非同期の待機、ソケットと TLS、ファイル配置、ゲームループとの連携を担当する。
  `Error` は操作、コード、要求 ID、詳細を分ける。ログ出力には任意の観測データを含めない。
- `Result::Ok` の比較結果にも不一致がある。`require_match` を呼ぶか `matched` を検査する。
  baseline 更新は明示指定が必要。生の画像内の秘密は呼び出し側でマスクする。
  Trace 内の秘匿済み記録は閲覧用で、再生用ファイルは別途 `Recording::save` で保存する。

## 機能別の受け入れ条件

C# の[公開 API](../bindings/dotnet/src)と[既存試験](../bindings/dotnet/tests)、
[プロトコル仕様](../protocol/specs)を基に整理した。
試験名の前半は [Rust 結合試験](../bindings/rust/tests) のファイル名、後半はテスト関数の識別用の接頭辞。
`consumer` は [独立プロジェクト](../tests/rust-consumer/src)、`managed` は
[既存の C# 読取側](../tests/testing-consumer/Program.cs) を指す。実行環境と結果は末尾の記録を参照。

### 組み込みと観測

| C# の機能 | Rust API | 試験と判定条件 |
| --- | --- | --- |
| Core／Runtime の生成・版・権限・破棄、GuaDistribution | `Context`, `Runtime`, `build_info`, `ensure_compatible`, `distribution` | `runtime/transactional_frames` でアダプター版と Player 投影、`distribution/packaged_schema` でスキーマの参照解決、既知の不正な selector を拒否。配布試験で RID、版、生成物ハッシュを個別に破壊しエラー文を照合 |
| UI フレーム、Bounds、State、ノード検索 | `publish`, `publish_with`, `Node`, `query`, `tree`, `player_tree` | `runtime/transactional_frames` で 2 件、未チェック、選択位置 0 を保持。不正なフレームでは直前の木を維持し Player では 1 件 |
| World Object Tree と距離・属性検索 | `WorldObject`, `Scalar`, `publish_world`, `world_for`, `query_world` | `runtime/explicit_world` で明示登録 3 件から door だけが一致。64 bit 整数の精度、Player の距離制約、reset 後の空の木を検査 |
| 操作の取得・イベント・キャンセル・厳格な reset | `Gesture`, `enqueue_for`, `consume`, `succeed`, `fail`, `poll`, `cancel`, `emit_observed` | `runtime/request_specific` で要求 ID、epoch、revision を照合。未処理 1 件で strict reset を拒否し epoch を保持。`testing/future_wakes` で要求の破棄をホスト失敗として確認 |
| 画像の公開・取得・次フレーム待機 | `set_screenshot`, `request_screenshot`, `consume_screenshot`, `capture`, `screenshot_png` | `runtime/screenshots` と `testing/captures_a_new_frame` で一回だけの結果、headless、reset 後の stale_session、通信時の ID・epoch・後続フレーム・PNG のバイト一致 |
| Inspector／MCP、WebSocket、認証と TLS | `start_bridge`, `start_network`, `Client::loopback`, `Client::network` | `mcp.py` で既存 CLI から ID 1 の完了、game 画面と hero 1 件を確認。`game.py` で誤鍵を拒否。`network.py` でテスト CA、名前不一致、未信頼、余分な応答フィールド・重複キー、キャンセル、鍵非露出 |
| GuaValue、列挙型、Observe、lint | `Catalog`, `Value`, `observe_owner`, `Property`, `Subscription`, `RemoteSubscription`, `lint` | `observations/value_catalog` でカタログ解放後の値、初回 2 件、差分 1 件、再読 0 件、旧カーソルの失効。`consumer/probe` で購読・ポーリング・解除・lint |
| GuaSpatial／SpatialHost、境界とバッチ | `Document`, `SpatialHost`, `SpatialLease`, `spatial_client`, `spatial_batch` | `observations/spatial_binding` と `spatial_loopback` でバッチ 1 の 2 件を照合し各状態と結果 ID を確認。二重取得、権限失効、無応答時の期限切れと取消結果も検査 |
| Semantic Game Actions、Raw Input、guard | `enable_inputs`, `allow_player_inputs`, `InputSession`, `GameAction`, `DispatchGuard`, `send_input`, `release_inputs` | `runtime/input_grants` と `consumer/probe` で権限・owner・完了を確認し、未許可の pointer を拒否。長押しの解放と破棄後の中立化を検査 |
| 仮想時計、停止中の進行、capability | `clock`, `ClockCommand`, `drain`, `Client::version` | `runtime/virtual_clock` でフレーム公開前に完了しない。`consumer/probe` で 25 ms の実行と非対応機能の拒否を確認 |

### テスト、診断と保存形式

| C# の機能 | Rust API | 試験と判定条件 |
| --- | --- | --- |
| GuaTestHost、ローカル／リモート、起動待ち | `TestHost`, `Client`, `Deadline::connect_loopback` | `testing/lazy_queries` で消費後も完了まで保留。`game.py` でゲーム出力の ID 1 とテストの ID 1 を突き合わせて、画面・World も検査。`consumer/--godot` で既存ゲームの title → loading |
| Assertions、Waits、Locator と操作 | `Locator` の `from_selector`, `within`, `by_action`, `expect`, `wait_for_count`, `act`, `click`, `press_key` | `testing/lazy_queries` と `count_predicate` で無効中は未送信、2 件で曖昧、再公開後は 0 件。安定待ちは同じフレームの再読を数えず 3 フレームを要求 |
| 非同期、期限・切断、診断 | `Wait`, `CancelToken`, `Pending`, `Error`, `TestSession`, `save_diagnostics` | `testing/future_wakes` と `session_keeps` で Drop 後の遅延完了を別処理し、元の TIMEOUT と後処理の失敗を両方保持。未処理 1 件を同じ epoch に限り清掃 |
| 別プロセスでの完了と入力解放 | `Client::execute_async`, `act_async`, `replay`, `release_inputs` | [remote.py](../native/gua-testing/tests/remote.py) と `consumer/main.rs`。欠落・遅延は TIMEOUT、誤 ID・重複・reset は UNCONFIRMED、キャンセルは CANCELLED、切断は DISCONNECTED。失敗の段階、要求 ID、hostConfirmed、ホストに残った入力と解放要求の結果を別々に照合 |
| SemanticSnapshots、Visual | `snapshot`, `compare_rgba`, `compare_png`, `Baseline`, `Comparison` | `artifacts/normalized_snapshot` と `rgba_and_png` でマスク後の JSON、差分、閾値、比較画素数、diff.png を検査。`consumer/artifacts` と `managed/Artifacts` が両方向の semantic と PNG の baseline を再比較 |
| Recorder、Recording、Replayer、診断履歴 | `Recording::append/parse/load/save/import_diagnostics`, `replay_async` | `artifacts/diagnostics_import` でペア 1 件、未対応 2 件。`recording_preflight` で v1・v2・MCP の件数と不正値を検証。`testing/sensitive_steps` で不正な後続手順があれば初回送信も阻止。`consumer/artifacts` と `managed` で相互再生し完了 ID と ready を照合 |
| Timed Segment v1、変換と結果添付 | `TimedSegment`, `TimedResult` | `timed.rs` で 3 件の予定・送受信と ID を確認。遅い先頭完了は解放の送信を妨げない。キャンセル、lease 失効、中立化未確認を成功から除外。`consumer/artifacts` と `managed` が計画ファイルと値を持たない Trace 添付を相互検証 |
| TraceSession、Capture、Lifecycle、Reader、Report | `Trace::begin/action/record/write/tree/capture/screenshot/spatial_batch/recording/complete`, `TraceData::read/render_html` | `artifacts/trace_integrity` で秘匿、改ざん、保存失敗と主結果、未完了破棄、HTML 上限を確認。`trace_tree_capture` で異なる profile の getter を呼ばず、stale・failed を空の木にせず、画像の明示許可を要求。`observations/spatial_binding` で 2 件の受信結果を保存。`consumer/artifacts` と `managed` が要求相関、UI、記録参照、秘匿結果を両方向で確認 |

[testing-v1.json](../protocol/fixtures/testing-v1.json)、
[timed-testing-v1.json](../protocol/fixtures/timed-testing-v1.json)、
[spatial-host-r1.json](../protocol/fixtures/spatial-host-r1.json) と既存の
[Testing ABI 対応表](testing-abi.ja.md) に従う。同じ出力になったことに加え、
既知の件数、値、エラー、保存内容を検査する。TLS 試験の相手は専用のテストサーバーで、
平文ネットワークとループバックの相手には実際の Gua ホストも使う。

### Gua.Execution

| C# の機能 | Rust API | 試験と判定条件 |
| --- | --- | --- |
| Product、VerifiedProduct、ExistingProduct、IProductProvider、IBuildProvider | `Product::verify`, `VerifiedProduct`, 取得・ビルド関数 | `execution/verify_again` で展開後の改変を再検査し起動を阻止 |
| GitBuild、CheckoutSources | `GitBuild::acquire`, `CheckoutSources::resolve` | `execution/local_git_provider` で固定 SHA と承認 ref の到達関係をローカル Git で検証。別ブランチでは build を実行せず、作業用 checkout の削除後も対象ソースを解決 |
| ExecutionHost、ExecutionContext、IDeviceProvider、IDeviceSession、DeviceReservation | `ExecutionHost::run`, `DeviceSession`, `DeviceReservation`, `Deadline` | `execution/verify_again` と `runtime_registry` で清掃失敗時のロック保持と予約先不一致の拒否。`consumer/execution_probe` で二重予約を拒否 |
| StartMode、LocalProcessDevice、ILocalProcessSession、ILaunchedProcessSession | `StartMode::Launch/Attach`, `LocalProcess` | `consumer/--launch` で検証した実ファイルから起動。既存 PID への attach 解放後も操作可能。所有プロセスは終了し、元の PID への再接続を拒否 |
| RuntimeDevice、IRuntimeSession、RuntimeConnection、DeviceRegistry、IRuntimeKeyStore | `StartMode::AttachRuntime`, `RuntimeDevice::connect`, `RuntimeSession`, `DeviceRegistry`, 鍵取得関数 | `execution/runtime_registry` で認証とビルド標識を確認後に記録。誤標識ではファイルを作らず、保存データに鍵を含めない。未承認の平文接続を拒否 |

## 検証記録

固定した基準は比較用であり、変更後の実行結果とは区別する。
実装コミット [`8a35db3`](https://github.com/gua-project/gua/commit/8a35db347c6d1d04be85b1563798cf3f10871882)
を Windows 11 x64、MSVC 19.51、Rust 1.96.0、.NET SDK 10.0.401 で再ビルドした。
開発用 Release、remote 有効、PNG 有効、版 `0.0.0-ci`。ローカルログは `build/` 以下で、
配布物やリポジトリには含めない。

| 検証 | 結果 | 再現手順または記録 |
| --- | --- | --- |
| C ABI・実通信 | 30/30 | `ctest --test-dir build/rust-ci -C Release --no-tests=error --output-on-failure`、`ctest-12.log` |
| Rust | 29/29 | 展開先を `GUA_RUST_SDK` に指定して `cargo test --locked --manifest-path bindings/rust/Cargo.toml --all-features --all-targets`、`rust-code1.log` |
| .NET | Gua.Visual.Tests 384/384 | `dotnet test` を Release で実行。`csharp-12.log` |
| 既存ゲーム | Godot 4.7 GDScript の実プロセスで要求 1 が完了し start が消えて loading 1 件になった | `examples/godot-gdscript` の作業用コピーで `GUA_BRIDGE_PORT` を指定し `rust-consumer --godot <port>` を実行。`godot-rust-probe.log`。ゲーム側は基準ツリーのアダプター。初回 import は終了時に Windows 例外 0xC0000005、再 import とゲーム本体は正常終了 |
| .NET の追加試験 | Snapshots 32/32。Selector 通常構成 482 成功、1 スキップ。スキップした 1 件は TLS 構成で別途成功 | `snapshot-12.log`、`selector-12.log`、`tls-selector.log`。`GUA_ENABLE_BRIDGE_TLS=ON` と localhost 用 PEM で `VerifiedWssRequiresTrustedIssuerAndMatchingHost` を実行 |
| Rust の TLS 待ち受け | 通常版は TLS の要求を拒否。TLS 対応版は不一致の名前を拒否し localhost で認証後に画面を取得 | `8a35db3` の Runtime と [試験追加 `6591fcc`](https://github.com/gua-project/gua/commit/6591fcc3d9e2ecb5358c2c0cbbea18441f46db80)。`tests/rust-consumer/network.ps1 -NativeTls enabled`、`real-tls.log`。OpenSSL 3.6.3、テスト専用 CA |
| Cargo の独立導入 | win-x64 合格 | `scripts/test-rust-sdk.ps1`、`sdk12-external.log`。4 個のゲーム起動、認証・TLS クライアント 6 例、17 種の別プロセス試験、双方向交換、3 種の改変検出を実行。ローカルの C# はプロジェクト参照と同一ネイティブ資産を使用。NuGet のみの検証は CI で分ける |
| MCP | ホストと CLI で ID 1 が一致 | `tests/rust-consumer/mcp.py`、`sdk12-mcp.log` |

### 配布版の再現と未検証範囲

[PR ワークフロー](../.github/workflows/syntax-check.yml) の `Native bridge` では各 RID の
Release バイナリと同じコミットのオフラインビューアーから
[配布 ZIP](../scripts/stage-rust-sdk.ps1) を生成する。
後続の [独立導入試験](../scripts/test-testing-sdk.ps1) は `-IncludeRust` を指定し、
NuGet パッケージ内の 3 ライブラリとハッシュを照合してから、作業ツリー外の新しい Cargo
プロジェクトを `--locked --release` でビルドし、専用のゲーム・テストディレクトリから実行する。

| RID | 独立した Cargo と NuGet の組み合わせ |
| --- | --- |
| win-x64 | CI 結果待ち |
| linux-x64 | CI 結果待ち |
| osx-x64 | CI 結果待ち |
| osx-arm64 | CI 結果待ち |

- 共通実装では Rust の型、所有権、ポーリング、関数引数で表現した機能がある。
  Trace の購読とライフサイクルの自動収集、外部端末固有の統合の実行範囲は個別に追跡する。
  Timed Segment の標準 Runtime はリアルタイム送信と結果時刻を扱う。
  仮想時刻、ホスト適用時刻、同一 tick 適用を保証できない条件は事前に拒否する。
- `IosDevice` の実機展開と `MacRuntimeKeyStore` の Keychain 操作は端末プロバイダーと鍵取得関数の境界に残り、
  実機では未検証。Unity ゲーム、Inspector GUI、GitHub の実リポジトリを対象としたビルドは未実行。
  Bevy Plugin は採用未決定。Godot／Unity 固有の起動 API、NUnit 固有の構文は対象外。
- CI の ZIP とタグ付きの正式公開は区別する。リリースの発行やタグ作成は行っていない。
