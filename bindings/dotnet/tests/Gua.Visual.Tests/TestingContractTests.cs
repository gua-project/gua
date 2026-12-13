using System.Text.Json;
using System.Text.Json.Serialization;
using Gua.Core;
using Gua.Testing;
using Gua.Testing.Recording;
using Gua.Testing.Snapshots;
using Gua.Testing.Visual;
using NUnit.Framework;
using StbImageWriteSharp;

namespace Gua.Visual.Tests;

// Also run against the pre-migration assembly. Expectations are data, not a second implementation.
public sealed class TestingContractTests
{
    private readonly JsonElement data = JsonSerializer.Deserialize<JsonElement>(
        File.ReadAllText(Path.Combine(TestContext.CurrentContext.TestDirectory, "testing-v1.json")));
    private string root = null!;
    private static readonly JsonSerializerOptions Web = new(JsonSerializerDefaults.Web)
    {
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.CamelCase) }
    };

    [SetUp] public void Create() => root = Directory.CreateTempSubdirectory("gua-contract-").FullName;
    [TearDown] public void Cleanup() => Directory.Delete(root, true);

    [Test]
    public void NormalizationAndRemaskingRespectIdentityAndOrder()
    {
        var rules = data.GetProperty("options").GetProperty("rules").Deserialize<SemanticSnapshotRule[]>(Web)!;
        var options = new SemanticSnapshotOptions
        {
            Rules = rules, BaselineDirectory = Path.Combine(root, "baselines"), ArtifactDirectory = Path.Combine(root, "runs"),
            WorldTreeProvider = () => data.GetProperty("world").GetRawText()
        };
        var ui = data.GetProperty("ui").GetRawText();
        var normalized = GuaSemanticSnapshots.NormalizeJson(ui, options.WorldTreeProvider(), options);
        Assert.That(JsonElement.DeepEquals(JsonSerializer.Deserialize<JsonElement>(normalized), data.GetProperty("normalized")), Is.True);
        Assert.That(normalized, Does.Contain("12345678901234567890123456789e1").And.Contain("123e-7"));
        var context = new SnapshotContext(ui);
        var missing = GuaSemanticSnapshots.CompareSnapshot(context, "menu", options);
        Assert.That(missing.Reason, Is.EqualTo("baseline_missing"));
        Directory.CreateDirectory(Path.GetDirectoryName(missing.BaselinePath)!);
        File.WriteAllText(missing.BaselinePath, data.GetProperty("baseline").GetRawText());
        var result = GuaSemanticSnapshots.CompareSnapshot(context, "menu", options);
        Assert.That(result.Matched, Is.False);
        Assert.That(result.Differences, Has.Count.EqualTo(2));
        Assert.That(result.Differences, Is.EqualTo(data.GetProperty("differences").Deserialize<SemanticSnapshotDifference[]>(Web)));
        foreach (var file in Directory.GetFiles(result.ArtifactPath))
            Assert.That(File.ReadAllText(file), Does.Not.Contain("old-secret").And.Not.Contain("new-secret"));
    }

    [Test]
    public async Task PngMaskAlphaAndInclusiveRatio()
    {
        var pixels = data.GetProperty("pixels");
        using var context = new GuaContext();
        void Publish(string field)
        {
            using var output = new MemoryStream();
            var rgba = pixels.GetProperty(field).EnumerateArray().Select(n => n.GetByte()).ToArray();
            new ImageWriter().WritePng(rgba, 3, 1, ColorComponents.RedGreenBlueAlpha, output);
            context.SetScreenshot("data:image/png;base64," + Convert.ToBase64String(output.ToArray()), 3, 1);
        }
        ScreenshotOptions Options(bool update) => new()
        {
            BaselineDirectory = root, ArtifactDirectory = root, UpdateBaselines = update,
            Masks = pixels.GetProperty("masks").Deserialize<GuaMaskRectangle[]>(Web)!,
            PixelThreshold = pixels.GetProperty("threshold").GetSingle(),
            MaxDifferentPixelRatio = pixels.GetProperty("maxRatio").GetDouble()
        };
        Publish("expected");
        await GuaVisualAssertions.ExpectScreenshotAsync(context, "frame", Options(true));
        Publish("actual");
        var result = await GuaVisualAssertions.ExpectScreenshotAsync(context, "frame", Options(false));
        Assert.That(result.Matched, Is.True);
        Assert.That(result.ComparedPixels, Is.EqualTo(pixels.GetProperty("compared").GetInt32()));
        Assert.That(result.DifferentPixels, Is.EqualTo(pixels.GetProperty("different").GetInt32()));
        Assert.That(result.DifferentPixelRatio, Is.EqualTo(pixels.GetProperty("ratio").GetDouble()));
    }

    [Test]
    public async Task RecordingAndTracePersistOnlyTheExpectedPublicFacts()
    {
        var path = Path.Combine(root, "flow.json");
        File.WriteAllText(path, data.GetProperty("recording").GetRawText());
        var recording = GuaRecordingFile.Load(path);
        GuaRecordingFile.Save(path, recording);
        var steps = GuaRecordingFile.Load(path).Steps;
        Assert.That(steps, Has.Count.EqualTo(2));
        Assert.That(steps.Select(s => s.RequestId), Is.EqualTo(new[] { 47, 48 }));
        Assert.That(steps.Select(s => s.EventId), Is.EqualTo(new[] { 51, 52 }));
        Assert.That(steps[0].SecretKey, Is.EqualTo("login"));
        Assert.That(File.ReadAllText(path), Does.Not.Contain("\"value\""));
        using var trace = new GuaTraceSession(new()
        {
            OutputDirectory = root, Secrets = data.GetProperty("secrets").Deserialize<string[]>()!,
            SavePolicy = GuaTraceSavePolicy.Always
        });
        var id = trace.BeginStep(GuaTraceStepKind.Action, "fixture");
        Assert.That(trace.Record(id, "contract", data.GetProperty("traceData")), Is.True);
        trace.EndStep(id, GuaTraceOutcome.Passed);
        Assert.That(await trace.CompleteAsync(GuaTraceOutcome.Passed), Is.True);
        var read = GuaTraceReader.Read(trace.ArtifactPath);
        Assert.That(read.Issues, Is.Empty);
        Assert.That(read.Events, Has.Count.EqualTo(3));
        Assert.That(read.Events.Select(e => e.Sequence), Is.EqualTo(new[] { 1, 2, 3 }));
        Assert.That(JsonElement.DeepEquals(read.Events.Single(e => e.Type == "contract").Data, data.GetProperty("redacted")), Is.True);
        Assert.That(File.ReadAllText(Path.Combine(trace.ArtifactPath, "events.jsonl")), Does.Not.Contain("secret"));
    }

    [Test]
    public async Task OverlappingSecretsAreFullyMaskedInLabelsKeysAndValues()
    {
        var overlap = data.GetProperty("overlap");
        using var trace = new GuaTraceSession(new()
        {
            OutputDirectory = root, Secrets = overlap.GetProperty("secrets").Deserialize<string[]>()!,
            SavePolicy = GuaTraceSavePolicy.Always
        });
        var id = trace.BeginStep(GuaTraceStepKind.Mark, "fixture token=x123456789private");
        Assert.That(trace.Record(id, "overlap", overlap.GetProperty("input")), Is.True);
        trace.EndStep(id, GuaTraceOutcome.Passed);
        Assert.That(await trace.CompleteAsync(GuaTraceOutcome.Passed), Is.True);
        var read = GuaTraceReader.Read(trace.ArtifactPath);
        Assert.That(read.Issues, Is.Empty);
        Assert.That(read.Events, Has.Count.EqualTo(3));
        Assert.That(JsonElement.DeepEquals(read.Events.Single(e => e.Type == "overlap").Data, overlap.GetProperty("expected")), Is.True);
        Assert.That(File.ReadAllText(Path.Combine(trace.ArtifactPath, "events.jsonl")),
            Does.Contain("fixture [redacted]").And.Not.Contain("token=x").And.Not.Contain("123456789private"));
    }

    [Test]
    public async Task ReplayPreflightStopsBeforeConnectingOrResolvingUnauthorizedSecrets()
    {
        var calls = new List<string>();
        var options = new GuaNativeReplayOptions { SecretResolver = key => { calls.Add(key); return null; } };
        var secretStep = data.GetProperty("recording").GetProperty("steps")[0].GetRawText();
        var inputStep = data.GetProperty("mixed").GetProperty("steps")[0].GetRawText();
        var mixed = $$"""{"schemaVersion":2,"steps":[{{secretStep}},{{inputStep}}]}""";
        var denied = await GuaNativeReplay.ReplayLoopbackAsync(1, mixed, options);
        Assert.That(denied.Status, Is.EqualTo(GuaReplayStatus.Unsupported));
        Assert.That(denied.Details.GetProperty("error").GetString(), Is.EqualTo("game_input_not_enabled"));
        Assert.That(calls, Is.Empty);

        var recording = data.GetProperty("recording").GetRawText();
        var cancelled = await GuaNativeReplay.ReplayLoopbackAsync(1, recording, options, new CancellationToken(true));
        Assert.That(cancelled.Status, Is.EqualTo(GuaReplayStatus.Cancelled));
        Assert.That(cancelled.Details.GetProperty("error").GetString(), Is.EqualTo("cancelled"));
        Assert.That(calls, Is.Empty);

        var missing = await GuaNativeReplay.ReplayLoopbackAsync(1, recording, options);
        Assert.That(missing.Status, Is.EqualTo(GuaReplayStatus.Invalid));
        Assert.That(missing.Details.GetProperty("error").GetString(), Is.EqualTo("missing_secret"));
        Assert.That(calls, Is.EqualTo(new[] { "login" }));
    }

    private sealed class SnapshotContext(string ui) : IGuaContext
    {
        public string GetUiTreeJson() => ui;
        public GuaNodeState GetNodeState(string id) => throw new NotSupportedException();
        public string FindNodeById(string id) => throw new NotSupportedException();
        public string FindNodeByRole(string role, string? name = null) => throw new NotSupportedException();
        public string FindNodeByText(string text) => throw new NotSupportedException();
        public bool EnqueueClick(string id) => throw new NotSupportedException();
        public GuaActionError EnqueueAction(GuaActionRequest request, out ulong requestId) => throw new NotSupportedException();
        public bool TryPollActionEvent(out GuaActionEvent e) => throw new NotSupportedException();
        public bool TryPollActionEvent(ulong id, out GuaActionEvent e) => throw new NotSupportedException();
        public bool TryPollEvent(out GuaEvent e) => throw new NotSupportedException();
    }
}
