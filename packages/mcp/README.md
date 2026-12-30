# gui-mcp

## native gameをMCPから操作する

AIツールから「設定画面を読み、音量を変えて確認する」ために、MCPの呼出しを
実行中のgameのWebSocket bridgeへ渡すserverです。gameを起動・実装するものではありません。
接続先gameがframeを公開し、serverがtreeを読み、操作要求を送信し、
request IDに対応する完了を待ちます。必要な画面変化はその後の読取で確認します。

[MCP server入口runGuaMcpServer](src/index.ts)から、tool登録・bridge接続・完了待機を追えます。
送信前の失敗と送信後の完了不明は下のoutcome表で区別します。
通信断後に操作を無条件に再送すると、既に実行した操作を二重に行う可能性があります。
Worldは読取だけ、game inputとspatialはhostの明示許可と能力確認が必要です。
仮想時間はGuaClockを使う処理だけに作用します。

以下のUsageで接続先・成果物directoryを設定し、
[共通準備とMCP test/check](../../docs/developer-reading-guide.ja.md)でclient処理を確認します。
そのunit testは任意のgameでの実操作やengineの対応を保証しません。

Virtual-time tools are `get_clock`, `clock_install`, `clock_pause`,
`clock_run_for`, and `clock_resume`. They control only work explicitly connected
to GuaClock, not engine-global time.

`gui-mcp` is the MCP server for the Gua runtime UI automation protocol.

It proxies MCP tool calls to a running Gua WebSocket bridge, so game runtimes keep
owning the semantic UI tree while MCP clients consume the protocol.

## Usage

```sh
bunx gui-mcp@latest mcp
```

The server connects to `ws://127.0.0.1:8765` by default. Set
`GUA_BRIDGE_URL` for another runtime adapter and `GUA_ARTIFACT_DIR` to control
where recordings, baselines, and visual failure artifacts are written. The
artifact directory defaults to `.gua`; tool-provided names are sanitized and
cannot escape that directory.

For a native development or QA Network session, set `GUA_BRIDGE_URL` and supply
the shared key separately through `GUA_BRIDGE_KEY` (64 lowercase hex digits).
The client sends commands after the bridge acknowledges the key. Plaintext
`ws://` exposes the key and game data to interception and tampering; use it
only on a trusted, isolated development network.

For a TLS-enabled endpoint, configure `wss://` with the hostname or IP in its
certificate. WSS URLs with a literal IP address require Bun 1.4.0 or newer.
On earlier Bun versions, use a DNS name listed in the certificate.
To trust a private CA for this connection, set
`GUA_BRIDGE_CA_FILE` to its PEM file. Certificate errors stop the connection
before authentication, with no fallback to plaintext. For a native listener,
build with `GUA_ENABLE_BRIDGE_TLS=ON` and pass the PEM chain and matching
private key using `BridgeTlsOptions` on the Network constructor.

## Fixed simulation ticks

Use the native bridge of a development or QA build with remote automation enabled
and the **Debug** observation profile. Register a [game_time_v1](../../protocol/specs/game-time-v1.md)
callback and separately authorize the inputs you need. Only the registered work
advances. Inspect `gameLogic`, `timers`, `physics`, `tickUs`, the `can*` flags
and limits first. The sample controls game logic only. Engine timers and physics
keep their normal behavior. `clock_*` stays independent. No Playtest installation is needed.
Use one regular Debug connection. The paired `local_playtest_v1` controller
requires separate launcher checks and cannot be used for these MCP tools.

For the built Godot 4.7 sample, set `GUA_GAME_TIME_FIXTURE=1`,
`GUA_OBSERVATION_PROFILE=debug` and `GUA_BRIDGE_PORT=8765` in the **game process**.
Start `examples/godot-gdscript`. Configure your MCP client to run `bun run mcp`
from this checkout with `GUA_BRIDGE_URL=ws://127.0.0.1:8765`. Leave the key unset
for this local listener. For a Network listener follow [Usage](#usage) for the
separate key and TLS settings.

Keep one stdio session open. Call these tools one at a time, waiting for each
success. Replace the example epoch with the observed `sessionEpoch` and every
`controlId` with the MCP handle returned by **this** acquisition. Release existing
holds before acquiring. The sample publishes a holdable `right` button.

```text
get_game_time            {}
get_game_input_actions   {}
game_time_acquire        {"expectedSessionEpoch":1,"leaseMs":30000}
game_time_pause          {"controlId":1}
set_game_input_action    {"actionId":"right","value":true,"leaseMs":15000}
game_time_step           {"controlId":1,"ticks":10,"timeoutMs":3000}
get_ui_tree              {}
release_game_input_action {"actionId":"right"}
game_time_resume         {"controlId":1}
game_time_slow           {"controlId":1,"scale":0.5}
game_time_normal         {"controlId":1}
game_time_release        {"controlId":1}
```

Check the input completion and its `requestId` before stepping. Step succeeds
after the matching `stepId` has advanced all ten ticks, published a frame and
made a UI tree available in the same epoch. Check `frameSequence >= publishedFrame`
and `Position 10` in that tree. The sample starts at zero and advances 200,000 µs.
The simulation stays paused while you decide. World and screenshot publication
are independent. Resume before changing speed. Release restores the acquired
pause and scale, which in this sample are paused and 0.8.

Both leases count real time. The step and release `timeoutMs` defaults to 5000
(1–60000). Use a lease long enough for the interaction within `maxLeaseMs`.
On expiry, disconnect, cancellation or an uncertain response, **do not repeat
the operation**. Read `get_game_time` again, inspect `lastEnd`, `cleanup`,
`restored`, and actual game state. A lost reply can hide a completed tick.
`cleanup: "confirmed"` verifies this owner's input cleanup. `restored: true`
concerns time settings only. `takenOver` preserves the game's settings.
An empty input list on a new connection cannot verify an old owner.
Resolve failed or unknown recovery on the host. After loss, observe again
and acquire a fresh handle before further control or input. If an earlier
input lease expired before acquisition, the host can reject acquisition
with `invalid_state`. MCP retires that connection. Call `get_game_time`
on the fresh connection before requesting control again. Start a new
MCP session to return to ordinary input without acquiring. Replay has its
own input cleanup and must run outside a game time lease.

## 固定 tick でゲームを進める

リモート操作を有効にした開発版または QA 版を **Debug** プロファイルで起動し、
[ゲーム時間制御 v1](../../protocol/specs/game-time-v1.md) に処理を登録します。
ゲーム入力の許可は別に設定します。対象は登録した処理だけです。
最初に `gameLogic`、`timers`、`physics`、`tickUs`、`can*` と各上限を確認してください。
サンプルの対象はゲームロジックだけで、エンジン標準のタイマーや物理は動き続けます。
`clock_*` は引き続き GuaClock 専用です。Playtest は不要です。
通常の Debug 接続を1つ使います。`local_playtest_v1` の専用制御ポートは
起動元による照合が必要なため、通常の MCP の時間制御には使えません。

ビルド済みの Godot 4.7 サンプルでは、**ゲーム側**で `GUA_GAME_TIME_FIXTURE=1`、
`GUA_OBSERVATION_PROFILE=debug`、`GUA_BRIDGE_PORT=8765` を設定し、
`examples/godot-gdscript` を起動します。MCP クライアントには、
このリポジトリのルートで `bun run mcp` を実行する設定と
`GUA_BRIDGE_URL=ws://127.0.0.1:8765` を指定します。通常のループバック接続では鍵は不要です。
Network 接続では `GUA_BRIDGE_KEY` を URL と別に渡し、TLS の場合は `wss://` を使います。
プライベート CA は `GUA_BRIDGE_CA_FILE` で指定します。

同じ MCP セッションで、各操作の成功を待ってから次へ進みます。
下の `expectedSessionEpoch` は読み取った `sessionEpoch` に、`controlId` は
今回の取得で MCP が返した値に置き換えます。取得前に既存の保持入力を解除し、
入力一覧に長押しできる `right` があることを確認します。

```text
get_game_time            {}
get_game_input_actions   {}
game_time_acquire        {"expectedSessionEpoch":1,"leaseMs":30000}
game_time_pause          {"controlId":1}
set_game_input_action    {"actionId":"right","value":true,"leaseMs":15000}
game_time_step           {"controlId":1,"ticks":10,"timeoutMs":3000}
get_ui_tree              {}
release_game_input_action {"actionId":"right"}
game_time_resume         {"controlId":1}
game_time_slow           {"controlId":1,"scale":0.5}
game_time_normal         {"controlId":1}
game_time_release        {"controlId":1}
```

入力は `requestId` に対応する適用成功を確認します。step は同じ `stepId` で
10 tick 進み、更新後の UI フレームが公開されてから成功します。
同じ epoch の UI で `frameSequence >= publishedFrame` と `Position 10` を確認します。
初期位置 0 からの経過は 200,000 µs で、判断を待つ間も停止を保ちます。
World とスクリーンショットの更新は別途確認します。速度変更の前に再開し、
解放時には取得時の設定（この例では停止、0.8 倍）へ戻します。

制御権と入力の有効期限はどちらも実時間です。step と解放の `timeoutMs` は
1～60000、既定は 5000 です。操作に必要な時間を `maxLeaseMs` の範囲で確保してください。
失効・切断・キャンセル・応答不明時は**自動再送せず**、`get_game_time` で
`lastEnd` と実際の進行を確認します。`cleanup: "confirmed"` は自分の入力の解除、
`restored: true` は時間設定の復元を示します。`takenOver` ならゲーム側の設定を保ちます。
新しい接続の保持一覧が空でも、古い所有者の解除は確認できません。
復旧失敗や確認不能時はホストの状態を確認してください。制御を失った後は
再観測し、入力や時間操作の前に制御権を取得し直します。制御権の取得前に保持入力が
失効していた場合、取得は `invalid_state` で拒否されることがあります。MCP が古い接続を
閉じるので、`get_game_time` で新しい接続の状態を確認してから改めて取得します。
通常の入力だけに戻す場合は
新しい MCP セッションを開始します。Replay は入力を一括解除するため、制御権の解放後に実行します。

## Semantic actions

AI clients can inspect the tree and invoke all protocol v1 semantic actions:

- `get_ui_tree`, `wait_for_node`, `get_screenshot`, `get_logs`
- `get_world_object_tree`, `find_world_objects`, `wait_for_world_object`
- `click_node`, `focus_node`, `set_value`, `set_checked`, `select`, `scroll`, `press_key`
- `run_test` for a small wait/click sequence

When the bridge returns a `requestId`, action tools poll the correlated host
completion event. Enqueue acceptance alone is not reported as completion.

Semantic action tool failures retain `isError: true`. Transport failures also
include `outcome`, `stage`, and `requestSent` in the JSON text content:

- `not_sent` / `before_send`: the action was not submitted to the WebSocket,
  including failure to connect during the UI preflight.
- `completion_unconfirmed` / `awaiting_receipt`: the action was submitted, but
  its acceptance response was not obtained. `bridgeCommandId` identifies the
  submitted bridge command; a host `requestId` is not invented.
- `completion_unconfirmed` / `awaiting_completion`: acceptance supplied a
  `requestId`, but the correlated completion could not be obtained. Both IDs
  are retained when available.
- `completion_unconfirmed` / `awaiting_observation`: a legacy bridge returned
  a null receipt, but the subsequent UI observation could not be obtained.

Submission means the WebSocket send returned; it does not prove host receipt or
execution. Completion polling and legacy post-action observation stay on that
connection and stop on disconnect. A normal close, game log, or process exit
code (including zero) does not confirm the operation. Do not automatically
retry an unconfirmed action, particularly an exit action. Successful correlated
completion, explicit bridge rejection, and the legacy null-receipt success
format remain compatible.

World tools are read-only and use the observation profile fixed by the host. Set
`GUA_OBSERVATION_PROFILE=player` on the native host for player-facing MCP use;
tool arguments cannot elevate it to debug. `find_world_objects` accepts ID,
kind, label, tag, parent scope, visibility, active, and primitive state criteria.
It also accepts paired `relativeToObjectId` and nonnegative `maxDistance`, plus
an optional positive `limit`, for deterministic nearby search in host world
units. Query results include World snapshot metadata and aligned distances.
There is deliberately no world action tool.

The same host profile also projects the Semantic UI Tree and authorizes UI
actions before the bridge responds. In player mode, private or effectively
hidden nodes are indistinguishable from missing nodes, field rules are applied
before queries and waits, debug logs are omitted, and screenshots are disabled.
Neither `gui-mcp` nor WebMCP tool schemas accept an observation-profile override.

## Recording and replay

The existing replay tool is sequential: completion time is added before each
recorded delay. It does not advertise Timed Segment, strict application time or
same-tick application. The additive .NET Recording Timed Segment API uses a
common-origin send schedule and an explicitly ordered, owner-scoped host path;
see [the timing contract](../../protocol/specs/timed-segment-v1.md).

`start_recording` records subsequent semantic action tools. `stop_recording`
returns a `recording.schema.json` v1 document, and `save_recording` writes the
last completed recording under `<artifact-dir>/recordings`.

`replay_recording` accepts an inline recording, a saved recording name, or the
last completed recording. It supports recorded semantic wait conditions and
request-correlated completion. Sensitive `set_value` steps store only a
`secretKey`; replay values are supplied through the tool's in-memory `secrets`
map and are not written to the recording.
Coordinate fallback documents can be loaded, but replay rejects them by default;
MCP automation stays on semantic targets.

## Visual comparison

`compare_screenshot` compares the latest `data:image/png;base64` screenshot with
an explicit test name and renderer/OS variant. Baseline creation or replacement
requires `updateBaseline: true`. A failure writes `actual.png`, `expected.png`
when available, `diff.png`, and `comparison.json` under the artifact directory.
`get_visual_artifacts` returns the latest manifest and artifact paths.

