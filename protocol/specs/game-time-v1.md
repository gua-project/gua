# ゲーム時間制御 v1

AI が次の入力を選ぶ間も観測と通信を続け、登録したゲーム処理だけを止める。
`game_time_v1` の単位はホストが同期的に実行する固定 tick である。
例えば周期 20,000 µs で毎秒 50 単位移動する処理なら、右入力を適用して
10 tick 進めると 200,000 µs が経過し、X 座標は 10 増える。
ゲーム側の座標と、Gua の進行数・ゲーム時刻をそれぞれ確認する。

## 対応範囲

| ホスト | 登録・実行箇所 | 停止・再開 | 指定 tick | 低速 | テストで制御する対象 |
| --- | --- | --- | --- | --- | --- |
| Godot 4.7 GDScript | [GuaAutoAdapter](../../examples/godot-gdscript/addons/gua/gua_auto_adapter.gd) の `bind_game_time`、`update` | 対応 | 対応 | 対応 | [Node2D の位置](../../examples/godot-gdscript/scripts/main.gd) |
| Unity 6 | [GuaUnityRuntime](../../bindings/unity/Runtime/GuaUnityRuntime.cs) の `BindGameTime`、`Tick` | 対応 | 対応 | 対応 | [Transform の位置](../../examples/unity-smoke/Assets/GuaUnityFixture.cs) |
| Stride | [StrideUiAdapter](../../bindings/dotnet/src/Gua.Stride/StrideUiAdapter.cs) の `Runtime.BindGameTime`、`UpdateSimulation` と `AfterDraw` | 対応 | 対応 | 対応 | [Entity の位置](../../examples/dotnet-stride/Program.cs) |
| 未登録・Player 観測接続・AI Player 版・Shipping 版 | 能力を広告しない | 未対応 | 未対応 | 未対応 | なし |

各サンプルは `GUA_GAME_TIME_FIXTURE=1` のときだけ移動処理を登録する。
対応欄は登録した処理についての能力で、選べる操作はホストごとに制限できる。
サンプルはすべて `gameLogic` だけを宣言する。エンジン標準の物理ステップ、
タイマー、アニメーション、オーディオ、シーン全体の停止は 3 経路とも未対応。
`physics` や `timers` を宣言できるのは、その処理をホストが固定 tick ごとに
同期実行し、通常ループで二重に進めないと保証できる場合だけである。
描画回数、フレーム間隔、エンジン間の同一結果や決定性は保証しない。

`GuaClock` の仮想時刻、UI 操作、World Object の登録、ゲーム入力の許可は
それぞれ独立している。既存の時計をインストールしても時間制御は有効にならない。
ネイティブの開発版または QA 版でテスト対象を明示登録し、通常の Debug 接続または下記の専用制御接続で制御する。
実行経路は C ABI、C++、.NET、ネイティブ WebSocket ブリッジと
[通常の MCP](../../packages/mcp/README.md#固定-tick-でゲームを進める)。
MCP の `controlId` は同じサーバーセッション内の取得を識別する。
ブリッジには元の接続でホストの `controlId` を送る。step と解放の `timeoutMs` は MCP 側で扱う。
通常の MCP は単一の Debug 接続を使い、下記の 2 種類の Playtest 専用制御ポートには対応しない。
MCP、WebMCP、Inspector の通常 Replay に時間操作を自動追加しない。

## local_playtest_v1

開発・QA 用のゲームで Player 観測と時間制御を併用する場合の任意の起動契約。
通常の Player 起動に制御ポートや鍵は不要で、環境変数だけでは制御を有効にしない。
対応するホストは [ネイティブ Runtime](../../native/gua-runtime/include/gua/runtime.h)
と Godot 4.7 GDScript。Unity、Stride、Web、AI Player 版、Shipping 版はこの起動方法に対応しない。

1. 起動元は同じ子プロセスに `GUA_OBSERVATION_PROFILE=player`、`GUA_BRIDGE_PORT`、
   別の `GUA_PLAYTEST_CONTROL_PORT`、起動ごとにランダムな 32 バイトを小文字 64 桁の
   16 進数にした `GUA_PLAYTEST_CONTROL_KEY` を渡す。鍵はコマンドライン、ファイル、
   ログ、観測、AI の入力に含めない。ゲームは取得後に制御用の変数を環境から取り除く。
2. Player に設定した同一 Runtime で、他の待受や時間登録を開始する前に
   `gua_runtime_start_local_playtest_v1(runtime, player_port, control_port, key, policy, paused, scale)`
   を呼ぶ。Godot では `GuaAutoAdapter.start_local_playtest(player_port, control_port, key,
   tick, tick_us, scopes, controls)` を使い、停止中も `update` を続ける。
   双方とも IPv4 の `127.0.0.1` に限る。起動失敗時には片方だけを残さない。
3. Player の `get_version` は `local_playtest_v1` を返す。接続先や鍵を公開せず、
   `game_time_v1` を広告しない。制御接続では、起動元が接続先の PID を照合した後、
   WebSocket の最初のテキストメッセージで鍵だけを送る。サーバーは成功時に
   `{"type":"authenticated"}` を返し、失敗時にはアプリケーションデータを返さず閉じる。
   復旧確認用の新規接続も同じ認証を行う。非認証接続への再試行は禁止する。
4. 制御側は `local_playtest_v1` と登録済みの `game_time_v1` を広告する。
   起動元は双方の `get_observe_snapshot` で Player と Debug のプロファイル、同じ
   `sourceId` と `sessionEpoch` を照合し、制御範囲と能力を確認してから取得する。
   Debug の観測は起動元の照合専用とする。UI 操作は Player 接続を使う。
   ゲーム入力は時間と同一 owner から、Player が許可するボタン操作とキー押下に限り、
   `expectedProfile=1` のガード付きで送る。保持中のボタンは確認の要否や公開状態が
   変わっても、同じ所有者が最新の Player revision で確認なしに解除できる。
   自分の入力の一括解除は復旧時も許す。
5. 終了・切断・期限切れでは既存の所有者別の解除と設定復元を行う。
   `gua_runtime_stop_inspector_bridge` は両方の待受を閉じる。ホストの固定 tick 登録は
   継続するため、再登録前に `gua_runtime_bind_game_time_v1(runtime, nullptr, 0, 1)`
   または `unbind_game_time()` で明示的に解除する。

## network_playtest_v1

別の PC で動くゲームに接続するため、リモート機能付き開発・QA 版で明示的に起動する。
通常の起動、ローカルの組、単一の Network ブリッジにこの機能は追加されない。

1. ホストは観測プロファイルを Player にし、Player のゲーム入力とシミュレーションを明示的に許可する。
   `gua_runtime_start_network_playtest_v1(runtime, player, control_port, control_key, device_id, policy, paused, scale)`
   の `player` には `GUA_BRIDGE_NETWORK` の `gua_runtime_bridge_options_t` を渡す。
   Godot 4.7 では次のように呼ぶ。鍵は端末ごとに独立した 32 バイトの乱数を小文字 16 進 64 桁で
   別々に渡す。端末 ID は非ゼロの小文字 UUID とする。鍵と秘密鍵は URL、ログ、Planner、成果物に入れない。

   ```gdscript
   var started := ui.start_network_playtest(bind_ipv4, 8765, player_key, 8766,
           control_key, device_id, simulate, 20000, Adapter.GameTimeScope.LOGIC,
           Adapter.GameTimeControl.ALL, 100, 30000, 0.1, 0.9, false, 1.0,
           certificate_chain_file, private_key_file)
   ```

2. 両ポートは同じ明示 IPv4 アドレスと TLS 設定を使う。WSS には
   `GUA_ENABLE_BRIDGE_TLS=ON` と証明書チェーン・秘密鍵の両方が必要。
   クライアントは証明書の信頼性とホスト名を検証し、平文に切り替えない。
   両ファイルを省いた WS は鍵と通信内容を盗聴・改ざんできるため、信頼済み隔離 LAN に限る。
   両接続とも最初のテキストフレームで個別に鍵を送り、認証応答を確認してから要求する。
3. 両側の `get_version` で `network_playtest_v1`、`observe_v1`、`guarded_dispatch_v1`、
   一致する `buildId` を確認する。`game_time_v1` は制御側だけが広告する。
   [Observe の外枠](observe-transport-v1.md#network_playtest_v1)に含む `networkPlaytest` の
   端末 ID と起動 ID、本文の `sourceId` と `sessionEpoch` を照合する。
   Playtest 用ゲームは両側の Player UI に `playtest-build.<ゲームのビルド ID>` という
   ID のノードを一つだけ公開する。これは Gua ライブラリの `buildId` と別に照合する。
4. 観測側は読み取り専用で、制御側の観測も Player に限定する。時間を取得した同じ接続で
   ガード付き Player UI、許可済みのボタン、物理キーの単発入力を扱う。ボタンの長押しは
   同じ所有者で設定・解除する。所有権終了後、未消費のガード付き Player UI 操作は失効する。
   Core はキューに入れる時点で所有者と制御 ID を照合する。UI では消費時にも照合するため、
   同じ所有者が新たに時間制御を取得しても古いクリックは実行されない。
   制御側は Debug 観測、リセット、仮想時計の操作を提供しない。
   Player の画面取得は既定で無効。開発者が公開を許可したゲーム画面に限り、待受開始前に
   `gua_runtime_set_player_screenshot_enabled(runtime, 1)` を呼ぶ。
   Godot では `ui.attach` の後に `ui.context.set_player_screenshot_enabled(true)` の成功を確認する。
   画面に秘密や非公開の計測値を描かない。外部への映像送信は別途実行者の許可を必要とする。
5. 毎回の起動で同一ペア専用の公開 ID を生成する。再接続で制御権を移譲しない。
   応答喪失後のクライアントは操作を再送せず、元の端末・両ビルド・起動 ID・ソース・世代と
   `controlId` の証拠がそろったときだけ、`cleanup` と `restored` を独立に確認する。
   停止と再登録の手順はローカルの組と同じ。

## ホストの実装

```cs
runtime.BindGameTime(
    new GuaGameTimeOptions(20000, GuaGameTimeScope.GameLogic,
        GuaGameTimeControls.All, MaxStepTicks: 100, MaxLeaseMilliseconds: 30000,
        MinScale: .1, MaxScale: .9),
    tick => SimulateMovement(tick.DeltaSeconds),
    paused: true, scale: .8);
```

ゲームスレッド上で次の順序を保つ。

1. 停止中も回る更新処理で、実時間による入力 lease の更新と入力キューの処理を行う。
   ホストが適用を終えてから要求 ID に対応する成否を返す。
2. `PumpGameTime()` で固定 tick を取り出す。コールバックが正常に戻ったときだけ
   1 tick と数える。Godot では `(tick_index, delta_seconds)` を受け取り、
   同期完了を `true` で返す。組み込みアダプターは 1 回の更新で最大 64 tick を処理し、
   残りを次の更新へ持ち越す。1 tick の処理の途中で処理を中断しない。
3. 更新後に UI を収集し、正常なフレームを公開する。World Object の公開は別の処理である。
   UI が空でも公開が必要になる。観測・通信・復旧のループ自体を一時停止しない。

Godot と Unity はこの順序をアダプターが実装する。Stride では `Game.Update` から
`adapter.UpdateSimulation(applyInput)` を呼び、`Draw` の後で `adapter.AfterDraw` を呼ぶ。
入力を有効にした場合、`applyInput` は owner ごとに保持と解除を処理する。
通常モードで固定 tick 対象の処理を実行していた箇所からは呼び出しを外す。

[C ABI](../../native/gua-core/include/gua/gua.h) では構造体の `struct_size` を設定し、
`gua_bind_game_time_v1` で登録、`gua_consume_game_tick_v1` でトークンを取得する。
ホスト処理の完了を `gua_complete_game_tick_v1` に同じトークンで 1 回だけ通知する。
コールバック実行中に Gua のロックは保持しない。`gua_runtime_*` にも同じ操作がある。
[C++](../../native/gua-core/include/gua/gua.hpp) では `Context::poll_game_tick` と
`complete_game_tick`、`GameInputSession::game_time` が対応する。
失敗通知時は `faulted=true` とし、未実行分を中止する。処理の副作用の巻き戻しは行わない。
復旧と入力解除を確認したホストが明示的に登録解除、再登録する。

## テスト側

```cs
// bridge は接続済みの GuaWebSocketContext。ローカルなら runtime.CreateGameInputSession()。
using var owner = bridge.CreateGuardedDispatchSession();
using var control = owner.AcquireGameTime(15000);
if (!control.Acquired.Paused) control.Pause();
// 同じ owner で入力を送信し、要求 ID と適用成功を確認する。
var moved = await control.StepAsync(10, TimeSpan.FromSeconds(3), cancellationToken);
// moved.Tick、moved.AdvancedTicks、moved.GameTimeMicroseconds と更新後の UI を確認する。
// 同じ owner で入力を解除して適用成功を確認する。
control.Resume();
var slow = control.SlowMotion(.5);
var restored = control.Release();
```

[実行可能な共通テスト](../../bindings/dotnet/tests/GameTimeScenario.cs) は入力の開始、
解除、座標確認、低速の計測、切断と期限切れの確認を含む。ローカルテストは
`StepAsync` を待つ間もホストが更新できるようにする。同期的に制御する場合は
`BeginStep` で受理を確認し、ホスト更新後に `IsCompletedStep` で照合する。
`StepAsync` の実時間期限は要求の受付待ち、通信中、完了確認の全体に適用する。
タイムアウトやキャンセル時は操作権を手放す。リモートでは専用接続を閉じ、
別の接続で復旧状態を読む。結果が不明な操作を自動で再送しない。
切断の検出やすでに実行中の処理の終了には時間がかかることがある。

### 実エンジンでの確認

対象バージョンの開発用ライブラリとサンプルをビルドし、次の環境変数を設定する。
各テストは起動する子プロセスにだけ `GUA_GAME_TIME_FIXTURE` を指定し、
未登録時の拒否と登録時の動作を別々に検証する。

| テスト対象 | 起動に使う環境変数 |
| --- | --- |
| Godot | `GODOT_EXECUTABLE` を Godot 4.7 に設定。サンプルの GDExtension が必要 |
| Unity | `GUA_UNITY_PLAYER` をビルド済みサンプルに設定。Editor の場合は `UNITY_EXECUTABLE` と `GUA_UNITY_SCENE` を使う |
| Stride | `GUA_STRIDE_SAMPLE` を Windows 用の GuaStrideSample.exe に設定。Direct3D 11 が必要 |

```sh
dotnet test bindings/dotnet/tests/Gua.Godot.Visual.Integration.Tests --filter FullyQualifiedName~FixedGameTime
dotnet test bindings/dotnet/tests/Gua.Unity.Integration.Tests --filter FullyQualifiedName~FixedGameTime
dotnet test bindings/dotnet/tests/Gua.Stride.Tests --filter FullyQualifiedName~FixedGameTime
```

## プロトコル

`get_version` の `game_time_v1` を確認し、同一の接続で要求を送る。
[コマンド](../schema/commands.schema.json) に通常の正の要求 `id` を加える。
成功時はすべて [game-time-v1.schema.json](../schema/game-time-v1.schema.json)
の状態を返す。owner、権限、制御範囲を要求側から指定できない。

| type | 追加フィールド | 条件と結果 |
| --- | --- | --- |
| `get_game_time` | なし | 現在の能力、時刻、進行と復旧の状態を取得する |
| `game_time_acquire` | `expectedSessionEpoch`、`leaseMs` | 同一セッションで排他的に取得し、現在の停止状態と倍率を保存する |
| `game_time_pause` | `controlId` | `canPause` が必要。連続実行を停止する |
| `game_time_resume` | `controlId` | `canResume` が必要。現在の倍率で再開する |
| `game_time_step` | `controlId`、`ticks` | `canStep` が必要。停止中に正の整数 tick を予約する |
| `game_time_slow` | `controlId`、`scale` | `canScale` が必要。実行中に指定倍率を適用する |
| `game_time_normal` | `controlId` | `canScale` が必要。実行中に 1 倍へ戻す |
| `game_time_release` | `controlId` | 残りの進行を打ち切り、自 owner の入力を解除して設定を復元する |

C ABI の `gua_game_time_command_v1` では `guard` が取得時の epoch または取得後の
`controlId`、`count` が取得時の lease ミリ秒または進行時の tick 数に対応する。
未使用の数値は 0 とする。読み取り時だけ owner と guard をともに 0 にできる。

- 固定周期 `tickUs` は 100～1,000,000 µs。登録時の `tick` と `gameTimeUs` は 0。
  成功した各 tick に対して `gameTimeUs = tick × tickUs` を満たす。`paused` と `scale` は独立する。
- `maxStepTicks` は 1～10,000、`maxLeaseMs` は 1～60,000。対応しない step の上限は 0。
  倍率は有限で `0 < minScale ≤ scale ≤ maxScale < 1`。低速に未対応なら上下限は 0。
  通常の 1 倍は `game_time_normal` で選択する。ホストの初期値と復元値は `0 < scale ≤ 1`。
- 連続実行では単調時計の経過時間に設定倍率を掛け、周期に達するごとに固定 tick を発行する。
  倍率変更までの経過分には変更前の倍率を使う。停止、ホスト設定と復元で未消化時間を破棄する。
  手動 step の進行量は倍率に依存しない。制御期限と入力 lease、通信・復旧期限は実時間で扱う。
- `unsupported` は未登録または操作の非対応、`permission_denied` はプロファイルや owner の不一致、
  `invalid_request` は値や構造の不正、`invalid_state` は停止条件などの不一致を表す。
  古い識別子は `stale_session`、競合や処理中は `busy`、障害時の再取得は `host_failed`。
  不許可の操作を部分的に実行しない。期限切れによる復旧は要求の成否と独立している。

### 進行と観測の境界

入力の成功を確認してから進行を要求する。同じ owner の未処理の入力がある間は
step を受理しない。進行中は同じ owner の新しい通常入力を拒否する。
他 owner の入力やゲーム内イベントとの同時適用は保証しない。

受理時は新しい `stepId` と `stepState=pending`、`requestedTicks=N`、
`advancedTicks=0` を返す。最後の完了通知で `publishing` に移る。その後に収集を開始した
UI フレームの最初の正常な公開で `completed` と `publishedFrame` を記録する。
途中の進行数や、完了通知前から収集中だったフレームでは完了としない。
`sessionEpoch`、`controlId`、`stepId`、進行数 N、前後の tick とゲーム時刻の差、
停止状態を照合する。結果を読む UI は同じ epoch で `frameSequence ≥ publishedFrame` とする。
任意の時点で公開される World Object やスクリーンショットの同期は別途確認する。
中断後の `aborted` では、すでにホストへ渡した 1 tick が完了して実測数が増える場合がある。
コンテキストのリセットに成功するとフレーム番号が再開するため、旧 epoch の
`completed` は `idle` に戻し、完了フレームと要求・進行数を消去する。
総 tick 数とゲーム時刻、中断した step の実測数、復旧状態は保持する。

[Timed Segment v1](timed-segment-v1.md) のローカル .NET ホストは
`GuaSegmentClock.Simulation` を明示した計画でだけ入力完了後に次の境界まで進める。
offset と duration は周期の整数倍とする。Trace は simulation の範囲と実時間の送受信を
区別する。測定していない適用時刻を補完しない。

### 所有と復旧

`controlled` は操作権の存在、`owned` は現在の呼び出し元による所有を示す。
同じ `controlId` を知っている別接続には権限がない。取得後の接続で
入力も送る。操作権と別の用途で保持している入力を混ぜないよう、専用の owner を使う。

正常終了、切断、単調時計の期限切れ、入力 lease 失効、リセット、登録解除、tick 失敗で
取得時の `paused` と `scale` を復元する。ゲーム側の変更は `SetHostGameTime`
（Godot は `set_host_game_time`）を通す。同じ値の書き込みも引き継ぎとみなし、
`lastEnd=takenOver` と `restored=false` を残し、古い操作権による復元を拒否する。
`restored` は時間設定の復元だけを示す。入力とゲームの副作用は独立して扱う。

- 未消費の自 owner の入力を取り消し、保持中・適用中なら優先キューに解除を要求する。
  他 owner の保持には触れない。適用中の入力が遅れて完了した場合は再度解除する。
  `cleanup=pending` または `failed` の間は次の tick と新規取得を禁止する。
  `confirmed` は解除の成功を確認したか、解除対象がなかったことを示す。
- 解除失敗時は自 owner で解除を再試行できる。切断済みなら明示的なコンテキストの
  リセットで再要求する。権限を失った owner の遅延入力は再取得まで拒否する。
  入力 lease 失効後は新しい入力 owner が必要である。
- 入力 lease はホストが入力を取り出した時点から進む。適用や解除の処理中も期限を検査する。
  同じ owner・種類・対象・デバイスで保持を更新したときは、新しい有効な保持を
  古い保持の期限で解除しない。同じ検査で操作権と入力の両方が期限を越えていた場合、
  `lastEnd=expired` とし、入力側にも失効を記録する。再取得には新しい入力 owner が必要になる。
- 復旧状態は次の取得または再登録まで読み取れる。登録解除中や接続断では読めない。
  公開中のホストは入力、tick、フレーム、状態要求の処理時に期限を検査する。
  ホストの更新自体が止まっている間にゲームへ解除を適用したとは扱わない。
- 登録中のブリッジでは受信を中断した観測者がゲームスレッドを止めないよう、
  接続ごとに送信待ちの自動スナップショットを最新 1 件にまとめる。
  コマンドの応答、完了の相関 ID、時刻の確認は省略しない。
