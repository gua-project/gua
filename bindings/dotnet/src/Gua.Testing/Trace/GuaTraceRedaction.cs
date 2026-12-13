using System.Text;
using System.Text.Json;

namespace Gua.Testing;

// Runs before session buffers, queue, content hashes and disk serialization.
internal sealed class GuaTraceRedaction
{
    private readonly string? _secrets;
    private readonly string[]? _offline;
    internal GuaTraceRedaction(IReadOnlyList<string> secrets)
    {
        if (GuaTestingNative.CanUseForFiles()) _secrets = JsonSerializer.Serialize(secrets);
        else _offline = secrets.Where(s => !string.IsNullOrEmpty(s)).Distinct(StringComparer.Ordinal)
            .OrderByDescending(s => s.Length).ToArray();
    }

    internal string Text(string text)
    {
        if (_secrets is null) return OfflineText(text);
        if (_secrets == "[]") return text;
        using var result = GuaTestingNative.gua_testing_redact_v1(JsonSerializer.Serialize(text), _secrets, 0);
        return JsonSerializer.Deserialize<string>(result.Read())!;
    }

    internal byte[] Json(JsonElement value, bool sensitive = false)
    {
        if (_secrets is null)
        {
            using var stream = new MemoryStream();
            using (var writer = new Utf8JsonWriter(stream))
            {
                if (sensitive) writer.WriteStringValue("[redacted]");
                else WriteOffline(writer, value);
            }
            return stream.ToArray();
        }
        var raw = value.ValueKind == JsonValueKind.Undefined ? "null" : value.GetRawText();
        using var result = GuaTestingNative.gua_testing_redact_v1(raw, _secrets, sensitive ? 1 : 0);
        // Keep the original .NET UTF-8 escaping of event data and content-addressed blobs.
        using var clean = JsonDocument.Parse(result.Read());
        return JsonSerializer.SerializeToUtf8Bytes(clean.RootElement);
    }

    // Preserve the standalone Trace writer in the no-native distribution smoke.
    private string OfflineText(string text)
    {
        if (_offline!.Length == 0) return text;
        var output = new StringBuilder(text.Length);
        var maskedUntil = 0;
        for (var i = 0; i < text.Length; ++i)
        {
            var match = _offline.FirstOrDefault(secret => secret.Length <= text.Length - i &&
                string.CompareOrdinal(text, i, secret, 0, secret.Length) == 0);
            if (match is not null)
            {
                if (i >= maskedUntil) output.Append("[redacted]");
                maskedUntil = Math.Max(maskedUntil, i + match.Length);
            }
            else if (i >= maskedUntil) output.Append(text[i]);
        }
        return output.ToString();
    }

    private void WriteOffline(Utf8JsonWriter writer, JsonElement value)
    {
        switch (value.ValueKind)
        {
            case JsonValueKind.Object:
                writer.WriteStartObject();
                if ((value.TryGetProperty("sensitive", out var s) && s.ValueKind == JsonValueKind.True) ||
                    (value.TryGetProperty("mask", out var m) && m.ValueKind == JsonValueKind.True))
                    writer.WriteBoolean("redacted", true);
                else
                {
                    var fields = new SortedDictionary<string, JsonElement>(StringComparer.Ordinal);
                    foreach (var property in value.EnumerateObject())
                        if (!fields.TryAdd(OfflineText(property.Name), property.Value))
                            throw new InvalidDataException("Duplicate redacted key.");
                    foreach (var property in fields)
                    {
                        writer.WritePropertyName(property.Key);
                        WriteOffline(writer, property.Value);
                    }
                }
                writer.WriteEndObject();
                break;
            case JsonValueKind.Array:
                writer.WriteStartArray();
                foreach (var item in value.EnumerateArray()) WriteOffline(writer, item);
                writer.WriteEndArray();
                break;
            case JsonValueKind.String: writer.WriteStringValue(OfflineText(value.GetString()!)); break;
            case JsonValueKind.Undefined: writer.WriteNullValue(); break;
            default: value.WriteTo(writer); break;
        }
    }
}
