using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json;
using Gua.Testing.Snapshots;
using Gua.Testing.Visual;
using Gua.Core;
using Gua.Testing;
using Gua.Testing.Recording;

static void Check(bool ok, string what)
{
    if (!ok) throw new InvalidOperationException(what);
}

if (args[0] == "--incompatible")
{
    try
    {
        _ = GuaSemanticSnapshots.NormalizeJson("""{"screen":"game","nodes":[]}""");
        throw new InvalidOperationException("accepted an incompatible native library");
    }
    catch (NotSupportedException error) when (error.Message.Contains("ABI 1", StringComparison.Ordinal))
    {
        Console.WriteLine("C# refused ABI 2 before calling the snapshot function");
        return;
    }
}
if (args[0] is "--artifacts" or "--rust-artifacts")
{
    await Artifacts(args[1], args[0] == "--rust-artifacts");
    return;
}

static async Task Artifacts(string dir, bool rust)
{
    string FileAt(string name) => Path.Combine(dir, name);
    const string schema = "testing-command-v1.schema.json";
    Check(GuaDistribution.ValidateJson(schema, """{"op":"act","selector":{"id":{"value":"start"}},"action":"click"}""")
        && !GuaDistribution.ValidateJson(schema, """{"op":"act","selector":{"id":"start"},"action":"click"}""")
        && GuaDistribution.ValidateJson(schema, """{"op":"query","selector":{"role":{"value":"button"}}}""")
        && !GuaDistribution.ValidateJson(schema, """{"op":"act","selector":{},"action":"set_value"}"""),
        "packaged command schema or selector reference");
    var path = FileAt(File.ReadAllText(FileAt("trace-id")));
    var trace = GuaTraceReader.Read(path);
    Check(trace.Manifest is { PrimaryOutcome: "passed", Finalized: true, LastSequence: 5, CaptureMode: "streaming" }
        && trace.Issues.Count == 0 && trace.Manifest.Quality.Issues.Count == 0, "native trace quality");
    Check(trace.Events.Count == 5 && trace.Events.Select(e => e.Type).SequenceEqual(
        ["step.begin", "request.correlated", "request.completion", "attachment", "step.end"]), "trace event count or types");
    Check(trace.Events.All(e => e.StepId == trace.Events[0].StepId && e.TraceId == trace.Manifest.TraceId),
        "cross-step or cross-trace event");
    var completed = trace.Events[2].Data;
    var request = completed.GetProperty("request");
    Check(request.GetProperty("requestId").GetString() == "1" && request.GetProperty("sessionEpoch").GetString() == "1"
        && request.GetProperty("sourceId").GetString() == "game" && JsonElement.DeepEquals(request, trace.Events[1].Data)
        && completed.GetProperty("hostConfirmed").GetBoolean() && completed.GetProperty("succeeded").GetBoolean(),
        "missing correlated completion");
    Check(trace.Blobs.Count == 1 && JsonElement.DeepEquals(trace.Blobs.Single().Value,
        JsonSerializer.Deserialize<JsonElement>("""{"label":"[redacted]","private":{"redacted":true}}""")), "unsafe attachment");

    var recording = GuaRecordingFile.Load(FileAt("native.json"));
    Check(recording.Steps.Count == 1 && recording.Steps[0] is { RequestId: 1, Target.Id: "start",
        Action: GuaRecordedAction.click, Sensitive: false }, "native recording");
    GuaRecordingFile.Save(FileAt("managed.json"), recording);
    using var local = new GuaContext();
    local.BeginFrame("title");
    local.RegisterNode(new GuaNodeDescriptor("start", "button", "Start", new GuaBounds(0, 0, 40, 20)));
    local.EndFrame();
    var replay = GuaReplayer.ReplayAsync(local, recording, new() { ActionTimeout = TimeSpan.FromSeconds(3) });
    var timer = Stopwatch.StartNew();
    GuaActionRequest pending;
    while (!local.TryConsumeAction(GuaActionType.Click, "start", out pending))
    {
        Check(timer.Elapsed < TimeSpan.FromSeconds(3), "local enqueue");
        await Task.Delay(1);
    }
    Check(pending.RequestId == 1 && !replay.IsCompleted, "enqueue alone must not complete playback");
    local.BeginFrame("game");
    local.RegisterNode(new GuaNodeDescriptor("ready", "text", "Ready", new GuaBounds(0, 0, 40, 20)));
    local.EndFrame();
    local.EmitActionResult(new GuaActionEvent(pending.RequestId, pending.Action, true, GuaActionError.None, "start", "", false));
    var played = await replay;
    Check(played.Steps.Count == 1 && played.Steps[0] is { RecordedRequestId: 1, Completion: { RequestId: 1,
        NodeId: "start", Succeeded: true, Error: GuaActionError.None } }, "local completion");
    await GuaAssertions.Query(local).ById("ready").ResolveAsync(TimeSpan.FromSeconds(2));
    var options = new SemanticSnapshotOptions { BaselineDirectory = FileAt("semantic"), ArtifactDirectory = FileAt("artifacts") };
    var missing = GuaSemanticSnapshots.CompareSnapshot(local, "ready", options);
    Check(!missing.Matched && missing.Reason == "baseline_missing", "implicit baseline approval");
    Directory.CreateDirectory(Path.GetDirectoryName(missing.BaselinePath)!);
    File.Copy(FileAt("native-baseline.json"), missing.BaselinePath);
    var comparison = GuaSemanticSnapshots.ExpectSnapshot(local, "ready", options);
    Check(!comparison.BaselineUpdated && comparison.Differences.Count == 0, "native baseline");
    File.WriteAllText(FileAt("managed-baseline.json"), GuaSemanticSnapshots.NormalizeJson(local.GetUiTreeJson()));

    local.SetScreenshot("data:image/png;base64," + Convert.ToBase64String(File.ReadAllBytes(FileAt("frame.png"))), 1, 1);
    ScreenshotOptions Image(bool update) => new()
    {
        BaselineDirectory = FileAt("png"), ArtifactDirectory = FileAt("visual"), UpdateBaselines = update
    };
    await GuaVisualAssertions.ExpectScreenshotAsync(local, "frame", Image(true));
    var pixels = await GuaVisualAssertions.ExpectScreenshotAsync(local, "frame", Image(false));
    Check(pixels.Matched && pixels.ComparedPixels == 1 && pixels.DifferentPixels == 0, "packaged PNG comparison");
    if (rust)
    {
        var observed = GuaTraceReader.Read(FileAt(File.ReadAllText(FileAt("observation-trace-id"))));
        Check(observed.Issues.Count == 0 && observed.Manifest.Quality.Issues.Count == 0
            && observed.Events.Count == 8 && observed.Blobs.Count == 5, "Rust observation trace");
        JsonElement Blob(int i) => observed.Blobs[observed.Events[i].Data.GetProperty("blob").GetString()!];
        Check(observed.Events[1].Data.GetProperty("availability").GetString() == "available"
            && observed.Events[1].Data.GetProperty("host").GetProperty("sessionEpoch").GetString() == "1"
            && Blob(1).GetProperty("screen").GetString() == "game"
            && observed.Events[2].Data.GetProperty("channel").GetString() == "world"
            && observed.Events[3].Data.GetProperty("schema").GetString() == "gua.trace.recording.v1"
            && GuaDistribution.ValidateJson("trace-recording.schema.json", Blob(3).GetRawText())
            && observed.Events[4].Data.GetProperty("schema").GetString() == "gua.recording.references.v1"
            && Blob(4).GetProperty("steps").GetArrayLength() == 1
            && Blob(4).GetProperty("steps")[0].GetProperty("requestId").GetString() == "1", "Rust recording projection");
        var before = observed.Events[5].Data;
        var delta = observed.Events[6].Data;
        var received = delta.GetProperty("received");
        Check(before.GetProperty("channel").GetString() == "observe"
            && before.GetProperty("continuity").GetString() == "subscription-start"
            && Blob(5).GetProperty("entries").GetArrayLength() == 1
            && Blob(5).GetProperty("entries")[0].GetProperty("value").GetProperty("value").GetInt32() == 5
            && Blob(5).GetProperty("catalogs").GetArrayLength() == 1
            && observed.Events[6].Type == "observation.change"
            && delta.GetProperty("intervalId").GetString() == before.GetProperty("metadata").GetProperty("intervalId").GetString()
            && delta.GetProperty("continuity").GetString() == "continuous"
            && delta.GetProperty("change").GetString() == "changed"
            && received.GetProperty("registrationId").ValueKind == JsonValueKind.String
            && received.GetProperty("before").GetProperty("value").GetInt32() == 5
            && received.GetProperty("after").GetProperty("value").GetInt32() == 6, "Rust Observe interval");
        var plan = GuaTimedSegmentFile.Load(FileAt("native-timed.json"));
        Check(plan.Inputs.Count == 3 && plan.Inputs[1] is { Sensitive: true, SecretKey: "phrase", Value: null }
            && plan.Inputs[2].OffsetMilliseconds == 20, "Rust timed plan");
        GuaTimedSegmentFile.Save(FileAt("managed-timed.json"), plan);
        var timedTrace = GuaTraceReader.Read(FileAt(File.ReadAllText(FileAt("timed-trace-id"))));
        Check(timedTrace.Issues.Count == 0 && timedTrace.Events.Count == 3 && timedTrace.Blobs.Count == 1
            && timedTrace.Events[1].Data.GetProperty("schema").GetString() == "gua.timed-segment-result.v1", "timed attachment");
        var evidence = timedTrace.Blobs.Single().Value;
        var run = evidence.GetProperty("result");
        var rows = run.GetProperty("inputs");
        Check(evidence.GetProperty("schemaVersion").GetInt32() == 1 && rows.GetArrayLength() == 3
            && !evidence.GetRawText().Contains("private-input") && run.GetProperty("outcome").GetInt32() == 0
            && run.GetProperty("neutralConfirmed").GetBoolean() && run.GetProperty("cleanupSucceeded").GetBoolean()
            && !run.GetProperty("applicationTimingConfirmed").GetBoolean(), "timed result");
        var receipts = rows.EnumerateArray().Select((row, i) =>
        {
            var id = ulong.Parse(row.GetProperty("requestId").GetString()!);
            Check(id == (ulong)(i + 1) && row.GetProperty("succeeded").GetBoolean()
                && row.GetProperty("hostAppliedMilliseconds").ValueKind == JsonValueKind.Null, "timed completion");
            return new GuaTimedInputResult(i, row.GetProperty("scheduledMilliseconds").GetInt64(),
                row.GetProperty("sentMilliseconds").GetDouble(), id,
                row.GetProperty("resultReceivedMilliseconds").GetDouble(), null, true, row.GetProperty("errorCode").GetInt32());
        }).ToArray();
        File.Copy(pixels.BaselinePath, FileAt("managed-frame.png"));
        File.Copy(FileAt("native-frame.png"), pixels.BaselinePath, overwrite: true);
        var fromRust = await GuaVisualAssertions.ExpectScreenshotAsync(local, "frame", Image(false));
        Check(fromRust is { Matched: true, BaselineUpdated: false, ComparedPixels: 1, DifferentPixels: 0 }, "Rust PNG baseline");

        await using var sender = new GuaTraceSession(new()
        {
            OutputDirectory = dir, CaptureMode = GuaTraceCaptureMode.Streaming,
            SavePolicy = GuaTraceSavePolicy.Always, Secrets = ["fixture-secret"]
        });
        var step = sender.BeginStep(GuaTraceStepKind.Action, "Start");
        var completion = played.Steps[0].Completion ?? throw new InvalidOperationException("Missing replay completion");
        var epoch = completion.SessionEpoch ?? throw new InvalidOperationException("Missing replay epoch");
        var key = new GuaTraceRequest("game", epoch.ToString(), completion.RequestId.ToString());
        Check(sender.Correlate(step, key), "C# request correlation");
        Check(sender.Record(step, "request.completion", JsonSerializer.SerializeToElement(new
        {
            request = new { sourceId = key.SourceId, sessionEpoch = key.SessionEpoch, requestId = key.RequestId },
            hostConfirmed = true, succeeded = completion.Succeeded
        })), "C# host completion");
        Check(sender.Attach(step, "consumer.v1", JsonSerializer.SerializeToElement(new
        {
            label = "fixture-secret", @private = new { sensitive = true, value = "hidden" }
        })), "C# attachment");
        Check(GuaRecordingTrace.AttachTimedResult(sender, step,
            new GuaTimedSegmentResult(GuaSegmentOutcome.Succeeded, receipts, true, true, null)
            {
                MaxLatenessMilliseconds = plan.MaxLatenessMilliseconds,
                ExecutionTimeoutMilliseconds = plan.ExecutionTimeoutMilliseconds,
                CleanupTimeoutMilliseconds = plan.CleanupTimeoutMilliseconds
            }), "managed timed result");
        Check(!string.IsNullOrEmpty(GuaTraceCapture.Ui(sender, step, local, "game", "after")), "managed UI observation");
        Check(GuaRecordingTrace.Attach(sender, step, recording), "managed recording projection");
        using var owner = local.CreateObserveOwner(GuaObserveSource.World);
        var score = 5;
        using var property = owner.Property("score", () => GuaValue.Integer(score));
        property.Notify();
        using (var cursor = GuaTraceObservations.Subscribe(sender, step, local))
        {
            score = 6;
            property.Notify();
            Check(cursor.Poll(step, "input-complete"), "managed Observe change");
        }
        sender.EndStep(step, GuaTraceOutcome.Passed);
        Check(await sender.CompleteAsync(GuaTraceOutcome.Passed), "C# trace storage");
        File.WriteAllText(FileAt("managed-trace-id"), sender.TraceId);
    }
    var lib = OperatingSystem.IsWindows() ? "gua_testing.dll" : OperatingSystem.IsMacOS() ? "libgua_testing.dylib" : "libgua_testing.so";
    var packaged = Path.Combine(AppContext.BaseDirectory, "runtimes", RuntimeInformation.RuntimeIdentifier, "native", lib);
    Check(File.Exists(packaged), "missing native runtime asset");
    if (OperatingSystem.IsMacOS())
    {
        // Temporary directories can be visible through both /var and /private/var.
        var resolved = NativeLibrary.Load("gua_testing", typeof(GuaAssertions).Assembly, null);
        var expected = NativeLibrary.Load(packaged);
        try { Check(resolved == expected, $"Expected the package asset at {packaged}"); }
        finally { NativeLibrary.Free(expected); NativeLibrary.Free(resolved); }
    }
    else
    {
        using var process = Process.GetCurrentProcess();
        var modules = process.Modules.Cast<ProcessModule>().Select(m => m.FileName)
            .Where(file => Path.GetFileName(file).Equals(lib, StringComparison.OrdinalIgnoreCase)).ToArray();
        Check(modules.Length == 1 && Path.GetFullPath(modules[0]).Equals(Path.GetFullPath(packaged),
            OperatingSystem.IsWindows() ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal),
            $"Expected one loaded package asset at {packaged}, got {string.Join(", ", modules)}");
    }
    Console.WriteLine($"C# read the {(rust ? "Rust" : "C++")} trace, recording and baseline with {packaged}");
}

var mode = args[1];
if (mode.StartsWith("input-", StringComparison.Ordinal))
{
    var recording = File.ReadAllText(args[2]);
    var port = ushort.Parse(args[0]);
    var denied = await GuaNativeReplay.ReplayLoopbackAsync(port, recording);
    Check(denied.Status == GuaReplayStatus.Unsupported, "input must be opt-in");
    if (mode == "input-mcp")
    {
        string? Resolve(string key) => key == "chat-secret" ? "resolved-secret" : null;
        var refused = await GuaNativeReplay.ReplayLoopbackAsync(port, recording,
            new() { AllowGameInput = true, SecretResolver = Resolve });
        Check(refused.Status == GuaReplayStatus.Rejected && refused.Details.GetProperty("completedSteps").GetInt32() == 0
            && refused.Details.GetProperty("steps").GetArrayLength() == 1 &&
            refused.Details.GetProperty("steps")[0].GetProperty("result").GetProperty("error").GetString() == "confirmation_required",
            "recorded confirmation was trusted");
        var played = await GuaNativeReplay.ReplayLoopbackAsync(port, recording,
            new() { AllowGameInput = true, SecretResolver = Resolve, ConfirmedActionIds = ["chat"] });
        Console.WriteLine(played.Details);
        var attempts = played.Details.GetProperty("steps");
        Check(played.Status == GuaReplayStatus.Succeeded && played.Details.GetProperty("completedSteps").GetInt32() == 3 &&
            attempts.GetArrayLength() == 3, "incomplete MCP replay");
        for (int i = 0; i < 3; ++i)
        {
            var live = attempts[i].GetProperty("result");
            Check(attempts[i].GetProperty("recordedRequestId").GetInt32() == 12 + i &&
                live.GetProperty("requestId").GetInt32() == 1 + i && live.GetProperty("hostConfirmed").GetBoolean()
                && live.GetProperty("succeeded").GetBoolean(), "wrong MCP completion");
        }
        Check(played.Details.GetProperty("cleanupStatus").GetInt32() == 0 &&
            played.Details.GetProperty("cleanup").GetProperty("requestId").GetInt32() == 4, "wrong MCP cleanup");
        return;
    }
    using var token = new CancellationTokenSource();
    if (mode.EndsWith("-cancel", StringComparison.Ordinal)) token.CancelAfter(500);
    var replay = await GuaNativeReplay.ReplayLoopbackAsync(port, recording, new()
    {
        AllowGameInput = true,
        ActionTimeout = TimeSpan.FromSeconds(3)
    }, token.Token);
    var expected = mode switch
    {
        "input-success" => GuaReplayStatus.Succeeded,
        "input-failure" => GuaReplayStatus.Failed,
        "input-duplicate" => GuaReplayStatus.Unconfirmed,
        "input-cancel" or "input-poll-cancel" => GuaReplayStatus.Cancelled,
        "input-disconnect" => GuaReplayStatus.Disconnected,
        _ => throw new InvalidOperationException()
    };
    Console.WriteLine($"{replay.Status} {replay.Details}");
    Check(replay.Status == expected, "mixed replay result");
    var completed = mode == "input-success" ? 2 : mode == "input-disconnect" ? 0 : 1;
    var steps = replay.Details.GetProperty("steps");
    Check(steps.GetArrayLength() == (mode is "input-disconnect" or "input-duplicate" ? 1 : 2), "mixed attempt count");
    Check(replay.Details.GetProperty("completedSteps").GetInt32() == completed, "mixed completed count");
    var result = steps[0].GetProperty("result");
    Check(result.GetProperty("requestId").GetUInt64() == 1, "wrong input receipt");
    var cleanup = replay.Details.GetProperty("cleanup");
    if (mode == "input-duplicate")
    {
        Check(result.GetProperty("hostConfirmed").GetBoolean() && result.GetProperty("succeeded").GetBoolean(), "key not held");
        Check(replay.Details.GetProperty("cleanupStatus").GetInt32() == (int)GuaReplayStatus.Unconfirmed
            && cleanup.GetProperty("requestId").GetUInt64() == 1 && cleanup.GetProperty("stage").GetString() == "cleanup-enqueue"
            && !cleanup.GetProperty("hostConfirmed").GetBoolean() && cleanup.GetProperty("sideEffectsUnknown").GetBoolean(),
            "cleanup reused the key receipt");
    }
    else if (mode == "input-disconnect")
    {
        Check(!result.GetProperty("hostConfirmed").GetBoolean() && result.GetProperty("sideEffectsUnknown").GetBoolean(), "unknown input");
        Check(!cleanup.GetProperty("hostConfirmed").GetBoolean(), "cleanup was not confirmed");
    }
    else if (mode == "input-poll-cancel" && replay.Details.GetProperty("cleanupStatus").GetInt32() == -9)
    {
        Check(result.GetProperty("hostConfirmed").GetBoolean() && result.GetProperty("succeeded").GetBoolean(), "key not held");
        Check(!cleanup.GetProperty("hostConfirmed").GetBoolean() && cleanup.GetProperty("error").GetString() == "disconnected",
            "disconnected cleanup must be unconfirmed");
    }
    else
    {
        Check(result.GetProperty("hostConfirmed").GetBoolean() && result.GetProperty("succeeded").GetBoolean(), "key not held");
        Check(cleanup.GetProperty("hostConfirmed").GetBoolean() && cleanup.GetProperty("succeeded").GetBoolean()
            && cleanup.GetProperty("requestId").GetUInt64() == 2, "wrong cleanup result");
    }
    return;
}
using var context = new GuaWebSocketContext($"ws://127.0.0.1:{int.Parse(args[0])}/");
var start = GuaAssertions.Query(context).ById("start");
await start.WaitForActionableAsync(GuaActionType.Click, TimeSpan.FromSeconds(3));
if (mode == "rust-game")
{
    var result = await start.ClickAsync(TimeSpan.FromSeconds(3));
    Check(result is { RequestId: 1, Action: GuaActionType.Click, NodeId: "start", Succeeded: true,
        Error: GuaActionError.None, SessionEpoch: 1, FrameSequence: > 0, Revision: > 0 }, "Rust host completion");
    await GuaAssertions.Query(context).ById("ready").WhereVisible().ResolveAsync(TimeSpan.FromSeconds(2));
    Check(context.GetRemoteTree().Screen == "game", "Rust UI postcondition");
    using var world = JsonDocument.Parse(context.GetWorldObjectTreeJson());
    var objects = world.RootElement.GetProperty("objects");
    Check(objects.GetArrayLength() == 1 && objects[0].GetProperty("id").GetString() == "hero"
        && objects[0].GetProperty("state").GetProperty("playing").GetBoolean(), "Rust World postcondition");
    Console.WriteLine($"CONFIRMED {result.RequestId}");
    return;
}
if (mode == "legacy-duplicate")
{
    Check(context.EnqueueClick("start"), "legacy click not enqueued");
}
else if (mode == "duplicate")
{
    var first = await start.ClickAsync(TimeSpan.FromSeconds(3));
    Check(first is { RequestId: 72, Succeeded: true }, "missing first receipt");
}
if (mode == "replay")
{
    var recording = GuaRecordingFile.Load(args[2]);
    var replay = await GuaReplayer.ReplayAsync(context, recording, new()
    {
        SecretResolver = key => key == "login" ? "resolved-secret" : null,
        ActionTimeout = TimeSpan.FromSeconds(3)
    });
    Check(replay.Steps.Count == 2, "step count");
    Check(replay.Steps[0] is { RecordedRequestId: 47, Completion: { RequestId: 1, Succeeded: true,
        Sensitive: true, Value: "", SessionEpoch: 1, NodeId: "password" } }, "value completion");
    Check(replay.Steps[1] is { RecordedRequestId: 48, Completion: { RequestId: 2, Succeeded: true,
        SessionEpoch: 1, NodeId: "start" } }, "click completion");
    await GuaAssertions.Query(context).ById("ready").ResolveAsync(TimeSpan.FromSeconds(2));
    Console.WriteLine("replayed and observed");
    return;
}
using var stop = new CancellationTokenSource();
if (mode == "cancel") stop.CancelAfter(350);
try
{
    var limit = TimeSpan.FromMilliseconds(mode is "late" or "missing" ? 500 : 3000);
    var action = await start.ClickAsync(limit, TimeSpan.FromMilliseconds(5), stop.Token);
    Check(mode == "success", "unexpected success");
    Check(action is { RequestId: 1, Action: GuaActionType.Click, NodeId: "start", Succeeded: true,
        Error: GuaActionError.None, SessionEpoch: 1, FrameSequence: 1, Revision: 1 }, "wrong completion");
    await GuaAssertions.Query(context).ById("ready").WhereVisible().ResolveAsync(TimeSpan.FromSeconds(2));
    Check(context.GetRemoteTree().Screen == "game", "postcondition");
    Console.WriteLine("completed and observed");
}
catch (GuaActionException error)
{
    Console.WriteLine($"{error.Kind} {error.Message}");
    var expected = mode switch
    {
        "failure" => GuaActionFailureKind.Failed,
        "cancel" => GuaActionFailureKind.Cancelled,
        "missing" or "late" => GuaActionFailureKind.TimedOut,
        "wrong" or "duplicate" or "legacy-duplicate" or "disconnect" or "reset" => GuaActionFailureKind.Unconfirmed,
        _ => throw new InvalidOperationException("unexpected failure")
    };
    Check(error.Kind == expected, "wrong failure kind");
    bool duplicate = mode is "duplicate" or "legacy-duplicate";
    Check(error.RequestId == (mode == "wrong" || duplicate ? 72UL : 1UL), "receipt lost");
    Check(error.Message.Contains(duplicate ? "phase=enqueue" : "phase=completion"), "wrong failure phase");
    if (duplicate) Check(error.Message.Contains("unknown"), "missing unknown outcome");
    if (mode == "failure")
    {
        Check(error.Error == GuaActionError.Disabled, "host error");
        await start.ResolveAsync();
    }
}
