using System.Runtime.InteropServices;
using System.Text.Json;
using Gua.Core;
using Gua.Runtime;
using Gua.Testing;
using Gua.Testing.Recording;

foreach (var variable in new[] { "GUA_NATIVE_DIR", "GUA_RUNTIME_NATIVE_DIR", "GUA_TESTING_NATIVE_DIR" })
    if (!string.IsNullOrEmpty(Environment.GetEnvironmentVariable(variable)))
        throw new InvalidOperationException("Native override is forbidden: " + variable);
var output = Path.GetFullPath(args.LastOrDefault() ?? "evidence");
Directory.CreateDirectory(output);
var notices = Path.Combine(AppContext.BaseDirectory, "notices");
if (!Directory.Exists(notices) || !File.Exists(Path.Combine(notices, "Gua-MIT.LICENSE.txt")) ||
    !Directory.EnumerateFiles(notices).Any(path => Path.GetFileName(path).StartsWith("JsonSchema.Net-", StringComparison.Ordinal)))
    throw new Exception("Redistribution license notices are absent from the consumer output.");
var required = new[] { "recording.schema.json", "trace.schema.json", "selector.schema.json", "game-input-actions-v2.schema.json", "input-value-schema-v1.schema.json", "observe-v1.schema.json", "spatial-r1.schema.json", "timed-segment-v1.schema.json", "timed-segment-result-v1.schema.json" };
var expectedCommit = Environment.GetEnvironmentVariable("GUA_EXPECTED_COMMIT") ?? throw new Exception("Expected source commit is required.");
using var viewerMetadata = JsonDocument.Parse(GuaDistribution.ViewerMetadata);
if (viewerMetadata.RootElement.GetProperty("sourceCommit").GetString() != expectedCommit) throw new Exception("Viewer provenance mismatch.");
File.WriteAllText(Path.Combine(output, "viewer-version.json"), GuaDistribution.ViewerMetadata);
foreach (var name in required)
    if (!GuaDistribution.SchemaNames.Contains(name)) throw new Exception("Missing packaged schema: " + name);
foreach (var name in GuaDistribution.SchemaNames) File.WriteAllText(Path.Combine(output, name), GuaDistribution.ReadSchema(name));
File.WriteAllText(Path.Combine(output, "LICENSE"), GuaDistribution.License);
File.WriteAllText(Path.Combine(output, "Viewer.LICENSES.txt"), GuaDistribution.ViewerLicenses);
File.WriteAllText(Path.Combine(output, "trace-observe-semantics.mjs"), GuaDistribution.ObserveSemanticsScript);
if (!GuaDistribution.ValidateJson("recording.schema.json", "{\"schemaVersion\":1,\"steps\":[]}") ||
    !GuaDistribution.ValidateJson("recording.schema.json", "{\"schemaVersion\":2,\"steps\":[]}") ||
    GuaDistribution.ValidateJson("recording.schema.json", "{\"schemaVersion\":99,\"steps\":[]}") ||
    !GuaDistribution.ValidateJson("selector.schema.json", "{\"id\":{\"value\":\"ready\"}}") ||
    GuaDistribution.ValidateJson("selector.schema.json", "{\"id\":42}")) throw new Exception("Offline schema validation failed.");
var recordingPath = Path.Combine(output, "legacy-recording.json");
File.WriteAllText(recordingPath, "{\"schemaVersion\":1,\"steps\":[{\"action\":\"click\",\"relativeMilliseconds\":0,\"preRevision\":1,\"postRevision\":2,\"sensitive\":false,\"target\":{\"id\":\"ready\"}}]}");
var legacy = GuaRecordingFile.Load(recordingPath);
if (legacy.SchemaVersion != 1 || legacy.Steps.Count != 1 || legacy.Steps[0].Target?.Id != "ready") throw new Exception("Legacy recording compatibility failed.");
GuaRecordingFile.Save(Path.Combine(output, "legacy-roundtrip.json"), legacy);
var unsupportedRecording = Path.Combine(output, "unsupported-ui-recording-v2.json");
File.WriteAllText(unsupportedRecording, File.ReadAllText(recordingPath).Replace("\"schemaVersion\":1", "\"schemaVersion\":2"));
try { GuaRecordingFile.Load(unsupportedRecording); throw new Exception("UI Recording reader accepted an undeclared version."); }
catch (InvalidDataException) { }

// Two package-local reference hops: action search -> action metadata -> input value schema.
const string actionSearch = """{"schemaVersion":2,"sessionEpoch":1,"revision":0,"context":"distribution-consumer","count":1,"truncated":false,"actions":[{"id":"move","description":"Move","valueType":"axis1d","holdable":false,"active":true,"bindings":[],"risk":"safe","requiresConfirmation":false,"valueSchema":{"type":"number"}}]}""";
if (!GuaDistribution.ValidateJson("game-input-action-search-v2.schema.json", actionSearch) ||
    GuaDistribution.ValidateJson("game-input-action-search-v2.schema.json", actionSearch.Replace("\"number\"", "\"invalid\"")))
    throw new Exception("Offline packaged schema reference closure failed.");

const string gameInputRecording = """{"schemaVersion":2,"steps":[{"action":"game_input","operation":"key_down","arguments":{"code":"KeyW"},"relativeMilliseconds":0,"preRevision":0,"postRevision":1,"sensitive":false},{"action":"game_input","operation":"pointer_wheel","arguments":{"deltaX":0,"deltaY":20},"relativeMilliseconds":100,"preRevision":1,"postRevision":2,"sensitive":false},{"action":"game_input","operation":"key_up","arguments":{"code":"KeyW"},"relativeMilliseconds":300,"preRevision":2,"postRevision":3,"sensitive":false}]}""";
if (!GuaDistribution.ValidateJson("recording.schema.json", gameInputRecording)) throw new Exception("Recording v2 import fixture violates the packaged schema.");
var segment = GuaTimedSegmentImport.FromRecording(gameInputRecording, 300, 20, 1000, 100);
var segmentPath = Path.Combine(output, "timed-segment-roundtrip.json");
GuaTimedSegmentFile.Save(segmentPath, segment);
var loadedSegment = GuaTimedSegmentFile.Load(segmentPath);
if (loadedSegment.SchemaVersion != 1 || loadedSegment.TimingProvenance != "legacy-unknown" ||
    !loadedSegment.Inputs.Select(input => input.OffsetMilliseconds).SequenceEqual(new long[] { 0, 100, 300 }) ||
    loadedSegment.Inputs[0].LeaseMilliseconds != 5000 || loadedSegment.Inputs[1].Target != "pixels" ||
    !GuaDistribution.ValidateJson("timed-segment-v1.schema.json", File.ReadAllText(segmentPath)))
    throw new Exception("Packaged timed segment import or file compatibility failed.");
var unsupportedSegment = Path.Combine(output, "unsupported-timed-segment-v2.json");
File.WriteAllText(unsupportedSegment, File.ReadAllText(segmentPath).Replace("\"schemaVersion\": 1", "\"schemaVersion\": 2"));
if (GuaDistribution.ValidateJson("timed-segment-v1.schema.json", File.ReadAllText(unsupportedSegment)))
    throw new Exception("Timed segment schema accepted an unknown version.");
try { GuaTimedSegmentFile.Load(unsupportedSegment); throw new Exception("Timed segment reader accepted an unknown version."); }
catch (InvalidDataException) { }

// A serialization fixture carries no evidence that Replay or a host input ran.
using (var timingTrace = new GuaTraceSession(new GuaTraceOptions { OutputDirectory = Path.Combine(output, "timing-fixture-trace"), SavePolicy = GuaTraceSavePolicy.Always }))
{
    var step = timingTrace.BeginStep(GuaTraceStepKind.Mark, "timing serialization fixture; Replay not executed");
    var fixture = new GuaTimedSegmentResult(GuaSegmentOutcome.Cancelled,
        new[] { new GuaTimedInputResult(0, 0, null, null, null, null, null, null) }, true, true, "caller-cancelled")
        { MaxLatenessMilliseconds = 20, ExecutionTimeoutMilliseconds = 1000, CleanupTimeoutMilliseconds = 100 };
    if (!GuaRecordingTrace.AttachTimedResult(timingTrace, step, fixture)) throw new Exception("Packaged timed-result serializer failed.");
    timingTrace.EndStep(step, GuaTraceOutcome.Passed);
    if (!await timingTrace.CompleteAsync(GuaTraceOutcome.Passed)) throw new Exception("Timing fixture Trace completion failed.");
    var read = GuaTraceReader.Read(timingTrace.ArtifactPath);
    if (!read.Manifest.Finalized || read.Issues.Count != 0 || read.Events.Count != 3) throw new Exception("Timed-result Trace round trip failed.");
    var attachment = Directory.GetFiles(Path.Combine(timingTrace.ArtifactPath, "attachments"), "*.json").Single();
    var fixtureJson = File.ReadAllText(attachment);
    if (!GuaDistribution.ValidateJson("timed-segment-result-v1.schema.json", fixtureJson) ||
        GuaDistribution.ValidateJson("timed-segment-result-v1.schema.json", fixtureJson.Replace("\"schemaVersion\":1", "\"schemaVersion\":2")))
        throw new Exception("Packaged timed-result schema validation failed.");
    File.WriteAllText(Path.Combine(output, "timed-result-serialization-fixture.json"), fixtureJson);
}

using (var trace = new GuaTraceSession(new GuaTraceOptions { OutputDirectory = Path.Combine(output, "trace"),
    SavePolicy = GuaTraceSavePolicy.Always, Secrets = new[] { "private", "private-token", "token=x", "x123456789tail" } }))
{
    var step = trace.BeginStep(GuaTraceStepKind.Mark, "package-only consumer private-token token=x123456789tail");
    using var data = JsonDocument.Parse("""{"field-private-token":"private-token","token=x123456789tail":"token=x123456789tail","child":{"sensitive":true,"value":"hidden"}}""");
    if (!trace.Record(step, "contract", data.RootElement)) throw new Exception("Trace recording failed.");
    trace.EndStep(step, GuaTraceOutcome.Passed);
    if (!await trace.CompleteAsync(GuaTraceOutcome.Passed)) throw new Exception("Trace completion failed.");
    var read = GuaTraceReader.Read(trace.ArtifactPath);
    if (!read.Manifest.Finalized || read.Issues.Count != 0 || read.Events.Count != 3 ||
        read.Events[0].Data.GetProperty("label").GetString() != "package-only consumer [redacted] [redacted]" ||
        read.Events[1].Data.GetProperty("field-[redacted]").GetString() != "[redacted]" ||
        read.Events[1].Data.GetProperty("[redacted]").GetString() != "[redacted]" ||
        !read.Events[1].Data.GetProperty("child").GetProperty("redacted").GetBoolean() ||
        File.ReadAllText(Path.Combine(trace.ArtifactPath, "events.jsonl")).Contains("hidden"))
        throw new Exception("Packaged Trace redaction or reading failed.");
    var report = GuaTraceReport.WriteHtml(trace.ArtifactPath, Path.Combine(output, "report.html"));
    if (!report.Succeeded) throw new Exception("Embedded Viewer failed: " + report.Error);
    var html = File.ReadAllText(report.Path!);
    if (!html.Contains("connect-src 'none'") || !html.Contains("gua-trace-data") || html.Contains("<script src=")) throw new Exception("Viewer is not self-contained.");
}
if (!args.Contains("--offline"))
{
    var nativeNames = OperatingSystem.IsWindows() ? new[] { "gua.dll", "gua_runtime.dll", "gua_testing.dll" } :
        OperatingSystem.IsMacOS() ? new[] { "libgua.dylib", "libgua_runtime.dylib", "libgua_testing.dylib" } : new[] { "libgua.so", "libgua_runtime.so", "libgua_testing.so" };
    foreach (var name in nativeNames)
        if (!File.Exists(Path.Combine(AppContext.BaseDirectory, name)) &&
            !File.Exists(Path.Combine(AppContext.BaseDirectory, "runtimes", RuntimeInformation.RuntimeIdentifier, "native", name)))
            throw new Exception("Native asset is absent from the consumer output: " + name);
    using var context = new GuaContext();
    context.BeginFrame("distribution-consumer");
    context.RegisterNode("ready", "status", "Ready", new GuaBounds(0, 0, 1, 1));
    context.EndFrame();
    if (!context.GetUiTreeJson().Contains("distribution-consumer")) throw new Exception("Core load failed.");
    var coreVersion = context.GetVersion();
    if (coreVersion.BuildId != expectedCommit) throw new Exception("Core provenance mismatch.");
    coreVersion.EnsureCompatible(protocolSchemaVersion: "2", abiVersion: 1);
    File.WriteAllText(Path.Combine(output, "core-version.json"), JsonSerializer.Serialize(coreVersion, new JsonSerializerOptions { PropertyNamingPolicy = JsonNamingPolicy.CamelCase }));
    using var runtime = new GuaRuntime();
    runtime.BeginFrame("distribution-consumer");
    runtime.RegisterNode(new GuaNodeDescriptor("ready", "status", "Ready", new GuaBounds(0, 0, 1, 1)));
    runtime.EndFrame();
    using var version = JsonDocument.Parse(runtime.GetVersionJson());
    if (version.RootElement.GetProperty("buildId").GetString() != expectedCommit) throw new Exception("Runtime provenance mismatch.");
    File.WriteAllText(Path.Combine(output, "runtime-version.json"), version.RootElement.GetRawText());
    // Loading proves packaging only. No engine launch, attach or feature capability is implied.
}
File.WriteAllText(Path.Combine(output, "result.json"), JsonSerializer.Serialize(new {
    rid = RuntimeInformation.RuntimeIdentifier, sourceCommit = expectedCommit, offline = args.Contains("--offline"),
    schemas = GuaDistribution.SchemaNames, embeddedViewer = true, legacyRecording = true,
    timedSegmentRoundtrip = true, timedResultSerialization = true, timingProvenance = loadedSegment.TimingProvenance, timedSegmentReplay = "not-executed",
    nativeLoad = !args.Contains("--offline"), engineAttach = "not-tested", featureSupport = "not-inferred"
}));
Console.WriteLine("Distribution consumer passed: " + output);
