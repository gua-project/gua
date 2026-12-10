using System.Text.Json;
using Gua.Core;
using Gua.Testing;
using StbImageSharp;
using StbImageWriteSharp;

namespace Gua.Testing.Visual;

public readonly record struct GuaMaskRectangle(int X, int Y, int Width, int Height);

public sealed class ScreenshotOptions
{
    public string BaselineDirectory { get; init; } = "baselines";
    public string ArtifactDirectory { get; init; } = Path.Combine("artifacts", "gua");
    public string? FailureDirectory { get; init; }
    public string BaselineVariant { get; init; } = "default";
    public float PixelThreshold { get; init; }
    public double MaxDifferentPixelRatio { get; init; }
    public IReadOnlyList<GuaMaskRectangle> Masks { get; init; } = [];
    public bool UpdateBaselines { get; init; }
    public bool WaitForStableSnapshot { get; init; }
    public int StableFrames { get; init; } = 3;
}

public sealed record ScreenshotComparisonResult(bool Matched, int Width, int Height, long ComparedPixels,
    long DifferentPixels, double DifferentPixelRatio, string BaselinePath, string? ArtifactPath, bool BaselineUpdated);

public enum ScreenshotComparisonOutcome { Matched, BaselineMissing, DimensionMismatch, PixelDifference }

public sealed record ScreenshotCheckpointResult(string CheckpointId, ScreenshotComparisonOutcome Outcome,
    ScreenshotComparisonResult Comparison);

public static class GuaVisualAssertions
{
    private const string PngPrefix = "data:image/png;base64,";

    public static async Task<ScreenshotComparisonResult> ExpectScreenshotAsync(
        IGuaContext context, string name, ScreenshotOptions? options = null, CancellationToken cancellationToken = default)
    {
        if (context is null) throw new ArgumentNullException(nameof(context));
        if (string.IsNullOrWhiteSpace(name)) throw new ArgumentException("Screenshot name is required.", nameof(name));
        options ??= new ScreenshotOptions();
        Validate(options);
        if (options.WaitForStableSnapshot)
            await GuaAssertions.WaitForStableSnapshotAsync(context, options.StableFrames, cancellationToken: cancellationToken).ConfigureAwait(false);

        var actualBytes = ReadScreenshot(context.GetDiagnosticsJson());
        var update = options.UpdateBaselines || string.Equals(Environment.GetEnvironmentVariable("GUA_UPDATE_BASELINES"), "1", StringComparison.Ordinal);
        var result = Compare(actualBytes, name, options, update, null, out var failure);
        if (failure != null) throw new InvalidOperationException(failure);
        return result.Comparison;
    }

    public static async Task<ScreenshotCheckpointResult> CompareCheckpointAsync(GuaWebSocketContext context, string checkpointId,
        ScreenshotOptions? options = null, string? baselinePath = null, TimeSpan? captureTimeout = null,
        CancellationToken cancellationToken = default)
    {
        if (context is null) throw new ArgumentNullException(nameof(context));
        if (string.IsNullOrEmpty(checkpointId) || checkpointId.Any(c =>
            !(c is >= 'a' and <= 'z' or >= 'A' and <= 'Z' or >= '0' and <= '9' or '-' or '_')))
            throw new ArgumentException("Use ASCII letters, digits, hyphens or underscores for a checkpoint ID.", nameof(checkpointId));
        options ??= new ScreenshotOptions();
        Validate(options);
        if (options.UpdateBaselines) throw new ArgumentException("Checkpoint comparison requires read-only baselines.", nameof(options));
        if (options.WaitForStableSnapshot)
            await GuaAssertions.WaitForStableSnapshotAsync(context, options.StableFrames, cancellationToken: cancellationToken).ConfigureAwait(false);
        var shot = await context.CaptureNextScreenshotAsync(captureTimeout ?? TimeSpan.FromSeconds(5), cancellationToken).ConfigureAwait(false);
        cancellationToken.ThrowIfCancellationRequested();
        return Compare(shot.DecodePng(), checkpointId, options, false, baselinePath, out _);
    }

    private static ScreenshotCheckpointResult Compare(byte[] actualBytes, string name, ScreenshotOptions options, bool update,
        string? baselinePath, out string? failure)
    {
        failure = null;
        var safeName = Sanitize(name);
        var variant = Sanitize(options.BaselineVariant);
        var baseline = Path.GetFullPath(baselinePath ?? Path.Combine(options.BaselineDirectory, safeName, variant + ".png"));
        if (!File.Exists(baseline))
        {
            if (update)
            {
                Directory.CreateDirectory(Path.GetDirectoryName(baseline)!);
                File.WriteAllBytes(baseline, actualBytes);
                return new(name, ScreenshotComparisonOutcome.Matched, new(true, 0, 0, 0, 0, 0, baseline, null, true));
            }
            var missingDir = CreateArtifactDirectory(options, safeName);
            File.WriteAllBytes(Path.Combine(missingDir, "actual.png"), actualBytes);
            var missingActual = ImageResult.FromMemory(actualBytes, StbImageSharp.ColorComponents.RedGreenBlueAlpha);
            WriteComparison(missingDir, new
            {
                schemaVersion = 1,
                name,
                variant = options.BaselineVariant,
                matched = false,
                baselineCreated = false,
                reason = "baseline_missing",
                width = missingActual.Width,
                height = missingActual.Height,
                comparedPixels = 0,
                differentPixels = 0,
                differentPixelRatio = 0,
                options.PixelThreshold,
                options.MaxDifferentPixelRatio,
                masks = options.Masks,
                baselinePath = baseline
            });
            failure = $"Screenshot baseline is missing: {baseline}. Artifacts: {missingDir}";
            return new(name, ScreenshotComparisonOutcome.BaselineMissing, new(false, missingActual.Width, missingActual.Height, 0, 0, 0, baseline, missingDir, false));
        }

        var expectedBytes = File.ReadAllBytes(baseline);
        var expected = ImageResult.FromMemory(expectedBytes, StbImageSharp.ColorComponents.RedGreenBlueAlpha);
        var actual = ImageResult.FromMemory(actualBytes, StbImageSharp.ColorComponents.RedGreenBlueAlpha);
        if (expected.Width != actual.Width || expected.Height != actual.Height)
            return FailDimension(expectedBytes, actualBytes, expected, actual, baseline, options, safeName, name, out failure);

        var diff = new byte[actual.Data.Length];
        long compared = 0, different = 0;
        for (var y = 0; y < actual.Height; y++)
        for (var x = 0; x < actual.Width; x++)
        {
            var offset = (y * actual.Width + x) * 4;
            if (options.Masks.Any(mask => x >= mask.X && y >= mask.Y && x < mask.X + mask.Width && y < mask.Y + mask.Height))
            {
                diff[offset + 3] = 255;
                continue;
            }
            compared++;
            var pixelDifferent = false;
            for (var channel = 0; channel < 4; channel++)
            {
                var delta = Math.Abs(expected.Data[offset + channel] - actual.Data[offset + channel]);
                diff[offset + channel] = (byte)delta;
                pixelDifferent |= delta / 255f > options.PixelThreshold;
            }
            if (pixelDifferent) different++;
            diff[offset + 3] = 255;
        }
        var ratio = compared == 0 ? 0 : (double)different / compared;
        if (ratio <= options.MaxDifferentPixelRatio)
        {
            var matchedDirectory = CreateArtifactDirectory(options, safeName);
            File.WriteAllBytes(Path.Combine(matchedDirectory, "actual.png"), actualBytes);
            WriteComparison(matchedDirectory, new
            {
                schemaVersion = 1,
                name,
                variant = options.BaselineVariant,
                matched = true,
                baselineCreated = false,
                reason = "matched",
                actual.Width,
                actual.Height,
                comparedPixels = compared,
                differentPixels = different,
                differentPixelRatio = ratio,
                options.PixelThreshold,
                options.MaxDifferentPixelRatio,
                masks = options.Masks,
                baselinePath = baseline
            });
            return new(name, ScreenshotComparisonOutcome.Matched, new(true, actual.Width, actual.Height, compared, different, ratio, baseline, matchedDirectory, false));
        }
        var directory = CreateArtifactDirectory(options, safeName);
        var diffBytes = PngBytes(diff, actual.Width, actual.Height);
        File.WriteAllBytes(Path.Combine(directory, "expected.png"), expectedBytes);
        File.WriteAllBytes(Path.Combine(directory, "actual.png"), actualBytes);
        File.WriteAllBytes(Path.Combine(directory, "diff.png"), diffBytes);
        WriteComparison(directory, new
        {
            schemaVersion = 1,
            name,
            variant = options.BaselineVariant,
            matched = false,
            baselineCreated = false,
            reason = "pixel_difference",
            actual.Width,
            actual.Height,
            comparedPixels = compared,
            differentPixels = different,
            differentPixelRatio = ratio,
            options.PixelThreshold,
            options.MaxDifferentPixelRatio,
            masks = options.Masks,
            baselinePath = baseline
        });
        failure = $"Screenshot comparison failed: ratio {ratio:F6} exceeds {options.MaxDifferentPixelRatio:F6}. Artifacts: {directory}";
        return new(name, ScreenshotComparisonOutcome.PixelDifference, new(false, actual.Width, actual.Height, compared, different, ratio, baseline, directory, false));
    }

    private static ScreenshotCheckpointResult FailDimension(byte[] expectedBytes, byte[] actualBytes, ImageResult expected, ImageResult actual, string baseline, ScreenshotOptions options, string safeName, string name, out string? failure)
    {
        var directory = CreateArtifactDirectory(options, safeName);
        File.WriteAllBytes(Path.Combine(directory, "expected.png"), expectedBytes);
        File.WriteAllBytes(Path.Combine(directory, "actual.png"), actualBytes);
        WriteComparison(directory, new
        {
            schemaVersion = 1,
            name,
            variant = options.BaselineVariant,
            matched = false,
            baselineCreated = false,
            reason = "dimension_mismatch",
            width = actual.Width,
            height = actual.Height,
            expectedWidth = expected.Width,
            expectedHeight = expected.Height,
            comparedPixels = 0,
            differentPixels = 0,
            differentPixelRatio = 0,
            options.PixelThreshold,
            options.MaxDifferentPixelRatio,
            masks = options.Masks,
            baselinePath = baseline
        });
        failure = $"Screenshot dimensions differ: expected {expected.Width}x{expected.Height}, actual {actual.Width}x{actual.Height}. Artifacts: {directory}";
        return new(name, ScreenshotComparisonOutcome.DimensionMismatch, new(false, actual.Width, actual.Height, 0, 0, 0, baseline, directory, false));
    }

    private static byte[] ReadScreenshot(string diagnosticsJson)
    {
        using var document = JsonDocument.Parse(diagnosticsJson);
        if (!document.RootElement.TryGetProperty("screenshot", out var screenshot) || screenshot.ValueKind != JsonValueKind.Object)
            throw new InvalidOperationException("Gua context has no screenshot.");
        var uri = screenshot.GetProperty("dataUri").GetString() ?? "";
        if (!uri.StartsWith(PngPrefix, StringComparison.OrdinalIgnoreCase))
            throw new NotSupportedException("Gua visual comparison v1 supports only data:image/png;base64 screenshots.");
        return Convert.FromBase64String(uri[PngPrefix.Length..]);
    }

    private static void Validate(ScreenshotOptions options)
    {
        if (options.PixelThreshold is < 0 or > 1) throw new ArgumentOutOfRangeException(nameof(options.PixelThreshold));
        if (options.MaxDifferentPixelRatio is < 0 or > 1) throw new ArgumentOutOfRangeException(nameof(options.MaxDifferentPixelRatio));
        if (string.IsNullOrWhiteSpace(options.BaselineVariant)) throw new ArgumentException("BaselineVariant is required.");
        if (options.Masks.Any(x => x.Width < 0 || x.Height < 0)) throw new ArgumentException("Mask dimensions cannot be negative.");
    }

    private static string CreateArtifactDirectory(ScreenshotOptions options, string name)
    {
        var parent = options.FailureDirectory is { Length: > 0 }
            ? Path.GetFullPath(options.FailureDirectory)
            : Path.GetFullPath(Path.Combine(options.ArtifactDirectory, name));
        var path = Path.Combine(parent, $"visual-{DateTimeOffset.UtcNow:yyyyMMddTHHmmssfffZ}-{Guid.NewGuid():N}");
        Directory.CreateDirectory(path); return path;
    }
    private static void WriteComparison(string directory, object value) => File.WriteAllText(Path.Combine(directory, "comparison.json"), JsonSerializer.Serialize(value, new JsonSerializerOptions { WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.CamelCase }));
    private static byte[] PngBytes(byte[] data, int width, int height) { using var stream = new MemoryStream(); new ImageWriter().WritePng(data, width, height, StbImageWriteSharp.ColorComponents.RedGreenBlueAlpha, stream); return stream.ToArray(); }
    internal static string Sanitize(string value) { var invalid = Path.GetInvalidFileNameChars(); var result = new string(value.Select(c => invalid.Contains(c) || char.IsControl(c) ? '_' : c).ToArray()).Trim(); return string.IsNullOrEmpty(result) ? "unnamed" : result; }
}
