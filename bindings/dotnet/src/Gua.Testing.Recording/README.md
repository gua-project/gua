# Gua.Testing.Recording

## 操作の流れを保存して再現する

設定画面で行ったクリックや値変更を、座標だけでなくsemantic targetと引数の列として保存します。
`GuaRecorder`で操作し、要求IDに対応する完了を受けて記録し、
`GuaReplayer`で対象を解決し直して各操作の完了を待ちます。
Recordingは再生する入力、Traceは実行時の事実を調べる証拠という役割の違いがあります。

通常Replayは逐次完了を待つ方式です。保持入力を区間開始からの時刻で送る必要がある場合だけ
[Timed Segment](../../../../protocol/specs/timed-segment-v1.md)を明示選択します。
秘密の入力は平文ではなく`secretKey`参照を記録し、再生時に呼び出し側が値を供給します。
記録ファイルがあっても、現在のtarget・許可・ゲーム状態で同じ結果になる保証はありません。

[GuaRecorder](GuaRecorder.cs)、
[GuaReplayer.ReplayAsync](GuaReplayer.cs)、
[RecordingTests](../../tests/Gua.Visual.Tests/RecordingTests.cs)が読む入口です。
下の使用例と[共通の確認準備とsuite別手順](../../../../docs/developer-reading-guide.ja.md)のVisual/Recording suiteで、相関・待機・秘密参照を確認します。

`Gua.Testing.Recording` records semantic Gua actions and replays them through the
normal request-ID-correlated action lifecycle. The package targets both `net10.0`
and `netstandard2.1`. It uses the native Testing library in `Gua.Testing`.

### Sequential loopback replay

The typed `GuaRecordingFile` API keeps its UI v1 format. For v1 JSON and
mixed v2 files the desktop API can run the shared native implementation
on its own loopback connection.

```csharp
var replay = await GuaNativeReplay.ReplayLoopbackAsync(17890,
    File.ReadAllText("flow.json"), new GuaNativeReplayOptions
    {
        SecretResolver = key => key == "login-password"
            ? Environment.GetEnvironmentVariable("TEST_LOGIN_PASSWORD") : null
    });
if (replay.Status != GuaReplayStatus.Succeeded)
    throw new InvalidOperationException($"Replay failed ({replay.Status})");
```

Only resolve keys the test is authorized to read. Game input defaults to
disabled. Set `AllowGameInput` and supply `ConfirmedActionIds` only when the
test and the host permit that input. A confirmation stored by MCP in a v2
file never grants permission for this run. Inspect `Details` for the first incomplete
step, live request IDs and the separate cleanup result. A cancelled or
disconnected replay can have already dispatched an input. Coordinate
fallbacks require an external executor. Timed segments retain their own API.

## Record actions

`GuaRecorder` measures monotonic elapsed time, captures the semantic revision
before and after each completed action, and stores only the semantic target and
action arguments. Calls are serialized so one recording has deterministic order.

```csharp
using Gua.Testing.Recording;

var recorder = new GuaRecorder(host.Context);
await recorder.ClickAsync(new(Id: "open-login"));
await recorder.SetValueAsync(new(Id: "email"), "player@example.com",
    waitCondition: GuaWaitConditions.Visible("email"));
await recorder.SetValueAsync(new(Id: "password"), password,
    sensitive: true, secretKey: "login-password");
await recorder.PressKeyAsync("Enter");

GuaRecordingFile.Save("recordings/login.json", recorder.Recording);
```

Sensitive values are never stored. A sensitive `set_value` step contains only a
`secretKey`; replay requires the caller to resolve it.

## Replay reliably

Replay waits for the correlated host completion of every semantic action. It does
not treat queue acceptance as success and it does not consume unrelated events.
By default a recorded semantic wait condition replaces the corresponding delay;
steps without a condition retain their recorded delay.

```csharp
var recording = GuaRecordingFile.Load("recordings/login.json");
var result = await GuaReplayer.ReplayAsync(host.Context, recording, new()
{
    SecretResolver = key => key == "login-password" ? password : null,
    ActionTimeout = TimeSpan.FromSeconds(5),
});
```

Supported conditions are produced by `GuaWaitConditions`: visible, hidden,
enabled, disabled, focused, unfocused, checked, unchecked, text, and value.
Coordinate fallback is disabled by default and requires both explicit permission
and a caller-provided executor.

## Import retained diagnostics

`GuaRecordingFile.ImportDiagnostics` pairs enqueued operations with observed events
by request ID. Current runtimes provide monotonic elapsed milliseconds, per-entry
revision, scroll deltas, checked values, key/modifier data, and scroll units. The
returned metadata reports unpaired operations and whether an older diagnostics
payload forced synthetic sequence-based timing. Use `FromDiagnostics` only when
that import metadata is not needed.

Recording version 1 follows `protocol/schema/recording.schema.json`.

## 有限 Timed Segment（明示的な拡張）

既存 Replay は逐次 completion 待ちであり、`PreserveDelays` は応答待ち時間を
次の delay に加える。厳密な送信予定には `GuaReplayer.ReplayTimedSegmentAsync` を使う。
条件 wait は区間の前後で既存 assertions を使い、区間内には入れない。

```csharp
using Gua.Runtime;

// 組み込み Unity / Godot と同じ同期 FIFO apply pump が動作している local runtime。
var segmentHost = new GuaRuntimeSegmentHost(runtime, adapterAppliesInOrder: true);
var segment = new GuaTimedSegment(1, 300, 50, 1000, 500,
[
    new(0, GuaGameInputKind.Keyboard, GuaGameInputOperation.Down, "KeyW", LeaseMilliseconds: 5000),
    new(0, GuaGameInputKind.Pointer, GuaGameInputOperation.MoveDelta, "delta:", X: 2),
    new(100, GuaGameInputKind.Keyboard, GuaGameInputOperation.Press, "Space"),
    new(300, GuaGameInputKind.Keyboard, GuaGameInputOperation.Up, "KeyW"),
]);
var timed = await GuaReplayer.ReplayTimedSegmentAsync(segmentHost, segment);
// 成功でも HostAppliedMilliseconds は取得不能なら null。適用時間の証明にはしない。
if (!timed.NeutralConfirmed) throw new InvalidOperationException("区間境界の解除が未確認です。");
```

offset は区間開始基準であり、開始応答が遅れても jump / release を遅らせない。
maxLateness 超過時は未送信を止める。結果は全入力（未送信も含む）、時間違反、
部分実行、cleanup の成功と中立確認を保持する。cleanup は caller cancel と独立した
実時間予算で、自 owner だけを扱う。未完了入力が残れば中立は未確認となる。
保持は明示 release で閉じ、lease は実時間 execution 予算 + lateness より長くする。
全操作数と execution + cleanup 時間を先に caller の予算に予約する。再送・lease
延長・途中再開はしない。再生ごとに新 owner を作る。同一 host の同時区間は禁止。

host は現在の capability と Action Map を確認し、保護 action には呼出しごとの
confirmation delegate が必要。変更された map では未送信操作を止める。秘密値は
`Func<string, JsonElement?>` resolver で供給し、結果・ファイルへコピーしない。
local host は native guarded enqueue / pure value preflight / owner health を必須とし、承認時の epoch / Action Map revision を
enqueue / consume の両方で照合する。対応しない古い native runtime は owner 作成前に拒否する。
全 payload と解決済み秘密を同一 native validator で開始前に検査する。owner の lease expiry
flag は disconnect まで保持され、既存 256 件の Trace journal の切詰めと他 owner の流量に依存しない。
ready result の chunk を取得できた場合は追加 sleep せず、実時間 deadline を照合して続ける。
semantic text Set は `SemanticValueType: GuaGameInputValueType.Text` を明示すれば stateless
として扱い、lease / release を要求しない。axis / vector の Holdable=false は許容する。
local runtime host は既定で realtime の game-input FIFO を使う。
[ゲーム時間制御 v1](../../../../protocol/specs/game-time-v1.md) を登録した Debug ホストでは
`segment with { Clock = GuaSegmentClock.Simulation }` で固定 tick を選べる。
全 offset と duration は tick 境界に合わせる。入力の完了を確認してから次の境界へ進み、
区間の終了時に元の停止状態と倍率を復元する。厳密な適用時刻と同 tick 一括適用は未対応。
`IGuaTimedSegmentHost` を実装する host は、
その時計の制御対象と apply 順序を明示し、全メソッドを短時間・non-blocking に保つ。
`Send` は preflight / marshal 後に `verifySendBoundary` を一度だけ呼び、その例外時は
enqueue しない。送信後に ID が取得できない場合は中立未確認として扱う。
停止 simulation でも実時間 execution / cleanup 期限は働く。

`GuaTimedSegmentFile.Save/Load` は独立 v1 plan を保存する。`GuaTimedSegmentImport.FromRecording`
は game-input-only v2 の明示変換で、元 offset / 順序と secretKey を保存するが元時計の
意味は `legacy-unknown`。UI、条件 wait、座標、閉じない hold、不十分な lease は拒否。
省略 / 0 lease は実効 5000ms、wheelUnit 省略は pixels を保存する。秘密 semantic text の
変換は `semanticValueType: id => GuaGameInputValueType.Text` のように型を明示する。
MCP / Inspector の通常 Replay はこの能力を広告せず、既存互換を維持する。
詳細契約は [Timed Segment v1](../../../../protocol/specs/timed-segment-v1.md)。

`GuaRecordingTrace.AttachTimedResult(trace, stepId, timed, profile)` は値を含まない
タイミング結果を `gua.timed-segment-result.v1` として明示添付する。Trace は再生しない。
添付 schema の検証に失敗した結果は保存しない。
# Trace integration

`GuaRecordingTrace.Attach(trace, stepId, recorder.Recording, profile)` validates and
attaches an explicitly created recording. Save/Load and replay behavior are unchanged.
The attachment uses `gua.trace.recording.v1` (`trace-recording.schema.json`): a
versioned envelope around an opaque redacted `recording` object. It is not a Recording
file and must not be loaded with the Recording parser.
Sensitive steps are masked in Trace; safe secret references and decimal-string request
IDs are kept in a separate `gua.recording.references.v1` attachment. Correlation uses
the related Trace step's confirmed source/epoch, never a guessed Recording epoch.
Trace attachments are evidence, not a guarantee of replayability. Rejected, timed-out,
and interrupted operations remain Trace events without fabricated Recording steps.
