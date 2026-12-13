using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using Gua.Core;

namespace Gua.Testing.Snapshots;

public enum SemanticSnapshotRuleAction { Mask, Ignore }

/// <summary>JSON Pointer pattern, with * matching one segment. ItemId optionally selects a UI node or World object.</summary>
public sealed record SemanticSnapshotRule(string Path, SemanticSnapshotRuleAction Action, string? ItemId = null);

public sealed class SemanticSnapshotOptions
{
    public string BaselineDirectory { get; init; } = "baselines/semantic";
    public string ArtifactDirectory { get; init; } = "artifacts/gua/semantic";
    public string BaselineVariant { get; init; } = "default";
    public bool UpdateBaselines { get; init; }
    public bool IncludeRuntimeMetadata { get; init; }
    public bool IncludeGeometry { get; init; }
    public Func<string>? WorldTreeProvider { get; init; }
    public IReadOnlyList<SemanticSnapshotRule> Rules { get; init; } = Array.Empty<SemanticSnapshotRule>();
    /// <summary>Optional capture of this explicit comparison, using only normalized in-memory data.</summary>
    public GuaTraceSession? Trace { get; init; }
    public string? TraceStepId { get; init; }
    /// <summary>The legacy comparison is Debug-only. Player attachment is rejected, including stored baselines.</summary>
    public GuaObservationProfile TraceProfile { get; init; } = GuaObservationProfile.Debug;
}

public enum SemanticDifferenceKind { Added, Removed, Changed, Order }
public sealed record SemanticSnapshotDifference(SemanticDifferenceKind Kind, string Path, string? ExpectedJson, string? ActualJson);
public sealed record SemanticSnapshotComparisonResult(bool Matched, bool BaselineUpdated, string Reason,
    string BaselinePath, string ArtifactPath, string RunId, IReadOnlyList<SemanticSnapshotDifference> Differences);

public sealed class SemanticSnapshotAssertionException : InvalidOperationException
{
    public SemanticSnapshotComparisonResult Result { get; }
    public SemanticSnapshotAssertionException(SemanticSnapshotComparisonResult result)
        : base($"Semantic snapshot {result.Reason}. Baseline: {result.BaselinePath}. Artifacts: {result.ArtifactPath}. " +
               "To approve a baseline, explicitly set UpdateBaselines=true or GUA_UPDATE_SEMANTIC_BASELINES=1.") => Result = result;
}

public static class GuaSemanticSnapshots
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.CamelCase) }
    };

    public static SemanticSnapshotComparisonResult ExpectSnapshot(IGuaContext context, string name, SemanticSnapshotOptions? options = null)
    {
        var result = CompareSnapshot(context, name, options);
        if (!result.Matched) throw new SemanticSnapshotAssertionException(result);
        return result;
    }

    public static SemanticSnapshotComparisonResult CompareSnapshot(IGuaContext context, string name, SemanticSnapshotOptions? options = null)
    {
        if (context is null) throw new ArgumentNullException(nameof(context));
        options ??= new();
        Validate(name, options);
        var ui = context.GetUiTreeJson();
        var world = options.WorldTreeProvider?.Invoke();
        var baseline = System.IO.Path.GetFullPath(System.IO.Path.Combine(options.BaselineDirectory, Key(name), Key(options.BaselineVariant) + ".json"));
        var runId = Guid.NewGuid().ToString("N");
        var artifact = System.IO.Path.GetFullPath(System.IO.Path.Combine(options.ArtifactDirectory, Key(name), Key(options.BaselineVariant), runId));
        var update = options.UpdateBaselines || Environment.GetEnvironmentVariable("GUA_UPDATE_SEMANTIC_BASELINES") == "1";
        JsonNode actual;
        JsonNode? expected;
        List<SemanticSnapshotDifference> differences;
        string reason;
        // Cross-process coordination also avoids Windows replacement failures while another test reads.
        using var gate = new Mutex(false, "gua-semantic-" + Key(baseline.ToUpperInvariant()));
        try { gate.WaitOne(); } catch (AbandonedMutexException) { /* Ownership was granted; atomic files remain readable. */ }
        try
        {
            // Today's rules are applied to both sides before any artifact is written.
            var comparison = Compare(ui, world, File.Exists(baseline) ? File.ReadAllText(baseline) : null, options);
            (actual, expected, differences, reason) = comparison;
            Directory.CreateDirectory(artifact);
            if (update)
            {
                Directory.CreateDirectory(System.IO.Path.GetDirectoryName(baseline)!);
                // Unique temporary files plus same-directory atomic replacement prevent partial reads under parallel approval.
                var temporary = baseline + "." + runId + ".tmp";
                try
                {
                    File.WriteAllText(temporary, Serialize(actual));
                    if (File.Exists(baseline)) File.Replace(temporary, baseline, null);
                    else File.Move(temporary, baseline);
                }
                finally { if (File.Exists(temporary)) File.Delete(temporary); }
                reason = "baseline_updated";
            }
        }
        finally { gate.ReleaseMutex(); }
        var result = new SemanticSnapshotComparisonResult(update || reason == "matched", update, reason, baseline, artifact, runId, differences.AsReadOnly());
        File.WriteAllText(System.IO.Path.Combine(artifact, "actual.json"), Serialize(actual));
        if (expected is not null) File.WriteAllText(System.IO.Path.Combine(artifact, "expected.json"), Serialize(expected));
        File.WriteAllText(System.IO.Path.Combine(artifact, "diff.json"), JsonSerializer.Serialize(differences, JsonOptions));
        // Do not retain raw runtime metadata or rule selectors that might contain sensitive values.
        File.WriteAllText(System.IO.Path.Combine(artifact, "comparison.json"), JsonSerializer.Serialize(result, JsonOptions));
        if (options.Trace is { } trace)
            GuaTraceCapture.JsonAttachment(trace, options.TraceStepId ?? "", "gua.semantic-comparison.v1", () =>
            {
                if (options.TraceProfile != GuaObservationProfile.Debug) throw new NotSupportedException();
                // Do not import files or include machine paths. Snapshot masking rules have already run.
                return JsonSerializer.Serialize(new { result.Matched, result.BaselineUpdated, result.Reason, result.RunId,
                    differences = result.Differences.Select(d => new { d.Kind, d.Path,
                        expected = d.ExpectedJson is null ? null : JsonNode.Parse(d.ExpectedJson),
                        actual = d.ActualJson is null ? null : JsonNode.Parse(d.ActualJson) }),
                    actual, expected }, JsonOptions);
            }, GuaObservationProfile.Debug);
        return result;
    }

    public static string NormalizeJson(string uiTreeJson, string? worldTreeJson = null, SemanticSnapshotOptions? options = null)
    {
        options ??= new(); Validate("snapshot", options);
        return Serialize(Compare(uiTreeJson, worldTreeJson, null, options).Actual);
    }

    private sealed record Comparison(JsonNode Actual, JsonNode? Expected,
        List<SemanticSnapshotDifference> Differences, string Reason);

    private static Comparison Compare(string ui, string? world, string? baseline, SemanticSnapshotOptions options)
    {
        GuaTestingNative.RequireV1();
        if (ui.Contains('\0') || world?.Contains('\0') == true || baseline?.Contains('\0') == true)
            throw new InvalidDataException("Invalid semantic snapshot JSON.");
        var settings = JsonSerializer.Serialize(new
        {
            options.Rules, options.IncludeRuntimeMetadata, options.IncludeGeometry
        }, JsonOptions);
        using var result = GuaTestingNative.gua_testing_snapshot_v1(ui, world, baseline, settings);
        return JsonSerializer.Deserialize<Comparison>(result.Read(), JsonOptions)
            ?? throw new InvalidDataException("Missing semantic snapshot result.");
    }

    private static string Serialize(JsonNode? node) => node?.ToJsonString(JsonOptions) + "\n";
    private static string Key(string value)
    {
        using var sha = SHA256.Create();
        var hash = BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(value))).Replace("-", "").ToLowerInvariant();
        var label = new string(value.Take(40).Select(c => c is >= 'a' and <= 'z' or >= 'A' and <= 'Z' or >= '0' and <= '9' or '-' or '_' ? c : '_').ToArray());
        return "s-" + label + "-" + hash;
    }
    private static void Validate(string name, SemanticSnapshotOptions options)
    {
        if (string.IsNullOrWhiteSpace(name) || string.IsNullOrWhiteSpace(options.BaselineVariant) || string.IsNullOrWhiteSpace(options.BaselineDirectory) || string.IsNullOrWhiteSpace(options.ArtifactDirectory))
            throw new ArgumentException("Name, variant and directories are required.");
    }
}
