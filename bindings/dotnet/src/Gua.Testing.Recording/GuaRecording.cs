using System.Diagnostics;
using System.Text.Json;
using System.Text.Json.Serialization;
using Gua.Core;
using Gua.Testing;

namespace Gua.Testing.Recording;

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum GuaRecordedAction { click, focus, set_value, set_checked, select, scroll, press_key, expand, collapse }

public sealed record GuaRecordingTarget(
    string? Id = null,
    string? Role = null,
    string? Name = null,
    string? Scope = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] bool CurrentFocus = false);

public sealed record GuaCoordinateFallback(float X, float Y);

public sealed record GuaRecordingStep(
    GuaRecordedAction Action,
    long RelativeMilliseconds,
    ulong PreRevision,
    ulong PostRevision,
    bool Sensitive,
    ulong RequestId = 0,
    ulong EventId = 0,
    GuaRecordingTarget? Target = null,
    GuaCoordinateFallback? CoordinateFallback = null,
    string? WaitCondition = null,
    string? Value = null,
    string? SecretKey = null,
    float DeltaX = 0,
    float DeltaY = 0,
    int ScrollUnit = 0,
    uint Modifiers = 0);

public sealed record GuaRecording(int SchemaVersion, IReadOnlyList<GuaRecordingStep> Steps);

public sealed record GuaDiagnosticsRecordingImport(
    GuaRecording Recording,
    bool UsedLegacySyntheticTiming,
    int PairedRequestCount,
    int UnpairedStepCount);

public static class GuaRecordingFile
{
    public static void Save(string path, GuaRecording recording)
    {
        if (string.IsNullOrWhiteSpace(path)) throw new ArgumentException("Recording path is required.", nameof(path));
        var json = ValidatedJson(recording);
        var fullPath = Path.GetFullPath(path);
        Directory.CreateDirectory(Path.GetDirectoryName(fullPath)!);
        File.WriteAllText(fullPath, json);
    }

    public static GuaRecording Load(string path)
    {
        if (string.IsNullOrWhiteSpace(path)) throw new ArgumentException("Recording path is required.", nameof(path));
        var json = File.ReadAllText(path);
        // Validate the original bytes before typed deserialization can drop members.
        ValidateV1(json);
        return JsonSerializer.Deserialize<GuaRecording>(json, JsonOptions)
            ?? throw new InvalidDataException("Recording is empty.");
    }

    public static GuaRecording FromDiagnostics(string json) => ImportDiagnostics(json).Recording;

    public static GuaDiagnosticsRecordingImport ImportDiagnostics(string json)
    {
        if (string.IsNullOrWhiteSpace(json)) throw new ArgumentException("Diagnostics JSON is required.", nameof(json));
        using var document = JsonDocument.Parse(json);
        var root = document.RootElement;
        var rootRevision = UInt64(root, "revision");
        var operations = ReadHistory(root, "operations")
            .Where(value => value.Phase is "" or "enqueued")
            .GroupBy(value => value.RequestId == 0 ? $"sequence:{value.Sequence}" : $"request:{value.RequestId}")
            .Select(group => group.OrderBy(value => value.Sequence).First())
            .ToArray();
        var events = ReadHistory(root, "events").Where(value => value.Phase is "" or "observed").ToArray();
        var eventByRequest = events.Where(value => value.RequestId != 0)
            .GroupBy(value => value.RequestId)
            .ToDictionary(group => group.Key, group => group.OrderBy(value => value.Sequence).Last());
        var source = operations.Concat(events.Where(value => value.RequestId == 0))
            .OrderBy(value => value.ElapsedMilliseconds ?? (long)value.Sequence)
            .ThenBy(value => value.Sequence)
            .ToArray();
        var legacyTiming = source.Any(value => value.ElapsedMilliseconds is null);
        var origin = source.Length == 0 ? 0 : source.Min(value => value.ElapsedMilliseconds ?? (long)value.Sequence);
        var paired = 0;
        var unpaired = 0;
        var steps = new List<GuaRecordingStep>(source.Length);

        foreach (var item in source)
        {
            if (!Enum.TryParse<GuaRecordedAction>(item.Action, ignoreCase: true, out var action)) continue;
            var completion = item.RequestId != 0 && eventByRequest.TryGetValue(item.RequestId, out var observed)
                ? observed
                : null;
            if (completion is null) unpaired++; else paired++;
            var sensitive = item.Sensitive;
            var target = string.IsNullOrWhiteSpace(item.NodeId)
                ? action == GuaRecordedAction.press_key ? new GuaRecordingTarget(CurrentFocus: true) : null
                : new GuaRecordingTarget(Id: item.NodeId);
            if (target is null) continue;
            var relative = (item.ElapsedMilliseconds ?? (long)item.Sequence) - origin;
            var value = sensitive ? null : ActionValue(item, action);
            steps.Add(new GuaRecordingStep(
                action,
                relative,
                item.Revision ?? rootRevision,
                completion?.Revision ?? item.Revision ?? rootRevision,
                sensitive,
                item.RequestId,
                completion?.Sequence ?? 0,
                target,
                WaitCondition: null,
                Value: value,
                SecretKey: sensitive ? item.RequestId == 0 ? $"event-{item.Sequence}" : $"request-{item.RequestId}" : null,
                DeltaX: item.DeltaX,
                DeltaY: item.DeltaY,
                ScrollUnit: item.ScrollUnit,
                Modifiers: item.Modifiers));
        }

        var recording = new GuaRecording(1, steps);
        Validate(recording);
        return new(recording, legacyTiming, paired, unpaired);
    }

    public static void Validate(GuaRecording recording) => ValidatedJson(recording);

    private static string ValidatedJson(GuaRecording recording)
    {
        if (recording is null) throw new ArgumentNullException(nameof(recording));
        string json;
        try { json = JsonSerializer.Serialize(recording, JsonOptions); }
        catch (ArgumentException) { throw new InvalidDataException("Invalid recording value."); }
        ValidateV1(json);
        return json;
    }

    private static void ValidateV1(string json)
    {
        if (json.Contains('\0')) throw new InvalidDataException("Invalid recording JSON.");
        if (!GuaTestingNative.CanUseForFiles())
        {
            ValidateOfflineV1(json);
            return;
        }
        using var result = GuaTestingNative.gua_testing_recording_v1(json);
        using var summary = JsonDocument.Parse(result.Read());
        // The original typed model only represents UI v1. Never deserialize
        // mixed inputs into it and silently discard the game-input arguments.
        if (summary.RootElement.GetProperty("schemaVersion").GetInt32() != 1)
            throw new InvalidDataException("GuaRecordingFile requires recording schemaVersion 1.");
    }

    // A file-only consumer can remove all native libraries. Use the embedded
    // schema for structure and retain v1's cross-field checks on that route.
    private static void ValidateOfflineV1(string json)
    {
        try
        {
            using var doc = JsonDocument.Parse(json, new JsonDocumentOptions { AllowDuplicateProperties = false });
            if (!doc.RootElement.TryGetProperty("schemaVersion", out var version) || version.GetInt32() != 1)
                throw new InvalidDataException("GuaRecordingFile requires recording schemaVersion 1.");
            var recording = JsonSerializer.Deserialize<GuaRecording>(json, JsonOptions);
            if (recording?.Steps is null) throw new InvalidDataException("Recording steps are required.");
            var schemaInput = json;
            // The historical typed writer also permits bool.TryParse casing.
            if (recording.Steps.Any(s => s?.Action == GuaRecordedAction.set_checked &&
                s.Value is not ("true" or "false") && bool.TryParse(s.Value, out _)))
            {
                var copy = System.Text.Json.Nodes.JsonNode.Parse(json)!;
                foreach (var step in copy["steps"]!.AsArray())
                    if (step?["action"]?.GetValue<string>() == "set_checked" &&
                        bool.TryParse(step["value"]?.GetValue<string>(), out var check))
                        step["value"] = check ? "true" : "false";
                schemaInput = copy.ToJsonString();
            }
            if (!GuaDistribution.ValidateJson("recording.schema.json", schemaInput))
                throw new InvalidDataException("Invalid recording schema.");
            long previous = 0;
            foreach (var s in recording.Steps)
            {
                if (s.RelativeMilliseconds < previous || s.PostRevision < s.PreRevision ||
                    (s.Target is { } t && !t.CurrentFocus && string.IsNullOrWhiteSpace(t.Id ?? t.Role)) ||
                    (s.Target?.Scope is { } scope && string.IsNullOrWhiteSpace(scope)) ||
                    (s.Sensitive && string.IsNullOrWhiteSpace(s.SecretKey)) ||
                    (s.WaitCondition is { } wait && string.IsNullOrWhiteSpace(wait)) ||
                    (s.Action != GuaRecordedAction.scroll && (s.DeltaX != 0 || s.DeltaY != 0 || s.ScrollUnit != 0)) ||
                    (s.Action != GuaRecordedAction.press_key && s.Modifiers != 0) ||
                    !float.IsFinite(s.DeltaX) || !float.IsFinite(s.DeltaY) ||
                    (s.CoordinateFallback is { } c && (!float.IsFinite(c.X) || !float.IsFinite(c.Y))))
                    throw new InvalidDataException("Invalid recording step.");
                previous = s.RelativeMilliseconds;
            }
        }
        catch (Exception ex) when (ex is JsonException or FormatException or InvalidOperationException)
        {
            throw new InvalidDataException("Invalid recording JSON.");
        }
    }

    private static IReadOnlyList<HistoryItem> ReadHistory(JsonElement root, string name)
    {
        if (!root.TryGetProperty(name, out var array) || array.ValueKind != JsonValueKind.Array) return [];
        var result = new List<HistoryItem>();
        foreach (var item in array.EnumerateArray())
        {
            result.Add(new(
                UInt64(item, "sequence"),
                String(item, "phase"),
                UInt64(item, "requestId"),
                String(item, "action"),
                String(item, "nodeId"),
                String(item, "value"),
                Bool(item, "sensitive"),
                OptionalInt64(item, "elapsedMilliseconds"),
                OptionalUInt64(item, "revision"),
                Float(item, "deltaX"),
                Float(item, "deltaY"),
                Bool(item, "boolValue"),
                String(item, "key"),
                UInt32(item, "modifiers"),
                Int32(item, "scrollUnit")));
        }
        return result;
    }

    private static string? ActionValue(HistoryItem item, GuaRecordedAction action) => action switch
    {
        GuaRecordedAction.set_checked => item.BoolValue.ToString().ToLowerInvariant(),
        GuaRecordedAction.press_key => item.Key,
        GuaRecordedAction.set_value or GuaRecordedAction.select => item.Value,
        _ => null,
    };

    private static string String(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() ?? "" : "";
    private static bool Bool(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.True;
    private static ulong UInt64(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetUInt64(out var result) ? result : 0;
    private static ulong? OptionalUInt64(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetUInt64(out var result) ? result : null;
    private static long? OptionalInt64(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetInt64(out var result) ? result : null;
    private static uint UInt32(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetUInt32(out var result) ? result : 0;
    private static int Int32(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetInt32(out var result) ? result : 0;
    private static float Float(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.TryGetSingle(out var result) ? result : 0;

    private sealed record HistoryItem(ulong Sequence, string Phase, ulong RequestId, string Action, string NodeId,
        string Value, bool Sensitive, long? ElapsedMilliseconds, ulong? Revision, float DeltaX, float DeltaY,
        bool BoolValue, string Key, uint Modifiers, int ScrollUnit);

    private static readonly JsonSerializerOptions JsonOptions = new(JsonSerializerDefaults.Web)
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };
}

public static class GuaWaitConditions
{
    public static string Visible(string id) => One("visible", id);
    public static string Hidden(string id) => One("hidden", id);
    public static string Enabled(string id) => One("enabled", id);
    public static string Disabled(string id) => One("disabled", id);
    public static string Focused(string id) => One("focused", id);
    public static string Unfocused(string id) => One("unfocused", id);
    public static string Checked(string id) => One("checked", id);
    public static string Unchecked(string id) => One("unchecked", id);
    public static string Text(string id, string expected) => Two("text", id, expected);
    public static string Value(string id, string expected) => Two("value", id, expected);
    private static string One(string kind, string id) => $"{kind}:{Uri.EscapeDataString(id)}";
    private static string Two(string kind, string id, string value) => $"{kind}:{Uri.EscapeDataString(id)}:{Uri.EscapeDataString(value)}";
}
