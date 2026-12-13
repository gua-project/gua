using System.Text.Json;

namespace Gua.Testing.Recording;

public enum GuaReplayStatus
{
    Succeeded = 0, Invalid = -1, Unsupported = -2, Ambiguous = -3, Rejected = -4, Failed = -5,
    TimedOut = -6, Cancelled = -7, Unconfirmed = -8, Disconnected = -9, StorageError = -10, InternalError = -11
}

/// <summary>Caller decisions are separate from the untrusted Recording document.</summary>
public sealed class GuaNativeReplayOptions
{
    public GuaReplayTimingMode TimingMode { get; init; } = GuaReplayTimingMode.PreferConditions;
    public TimeSpan ActionTimeout { get; init; } = TimeSpan.FromSeconds(1);
    public TimeSpan PollInterval { get; init; } = TimeSpan.FromMilliseconds(10);
    public TimeSpan CleanupTimeout { get; init; } = TimeSpan.FromSeconds(1);
    public bool AllowGameInput { get; init; }
    public IReadOnlyList<string> ConfirmedActionIds { get; init; } = Array.Empty<string>();
    public Func<string, string?>? SecretResolver { get; init; }
}

public sealed record GuaNativeReplayResult(GuaReplayStatus Status, JsonElement Details);

/// <summary>Sequential UI v1 or mixed v2 Replay on a dedicated loopback connection.
/// Cancellation retains the partial report and uses a separate cleanup deadline.</summary>
public static class GuaNativeReplay
{
    public static async Task<GuaNativeReplayResult> ReplayLoopbackAsync(ushort port, string recordingJson,
        GuaNativeReplayOptions? options = null, CancellationToken cancellationToken = default)
    {
        if (port == 0) throw new ArgumentOutOfRangeException(nameof(port));
        if (recordingJson is null) throw new ArgumentNullException(nameof(recordingJson));
        if (recordingJson.Contains('\0')) throw new InvalidDataException("Invalid recording JSON.");
        GuaTestingNative.RequireV1();
        options ??= new();
        var settings = JsonSerializer.Serialize(new
        {
            timingMode = options.TimingMode switch
            {
                GuaReplayTimingMode.PreferConditions => "preferConditions",
                GuaReplayTimingMode.PreserveDelays => "preserveDelays",
                _ => throw new ArgumentOutOfRangeException(nameof(options.TimingMode))
            },
            timeoutMs = Milliseconds(options.ActionTimeout),
            pollMs = Milliseconds(options.PollInterval),
            cleanupTimeoutMs = Milliseconds(options.CleanupTimeout),
            allowGameInput = options.AllowGameInput,
            confirmedActionIds = options.ConfirmedActionIds
        });
        using var validation = GuaTestingNative.gua_testing_recording_v1(recordingJson);
        if (validation.Status != GuaTestingNative.Ok) return Report(validation);
        using var recording = JsonDocument.Parse(recordingJson);
        var secrets = new Dictionary<string, string?>(StringComparer.Ordinal);
        var steps = recording.RootElement.GetProperty("steps").EnumerateArray();
        // Defer the actual refusal to the shared preflight, without invoking
        // a secret resolver for a recording the caller did not authorize.
        if (!steps.Any(step => step.TryGetProperty("coordinateFallback", out _) ||
            (!options.AllowGameInput && step.GetProperty("action").GetString() == "game_input")))
        {
            foreach (var step in steps)
            {
                if (cancellationToken.IsCancellationRequested) break;
                if (!step.GetProperty("sensitive").GetBoolean() || !step.TryGetProperty("secretKey", out var secret)) continue;
                var key = secret.GetString()!;
                if (!secrets.ContainsKey(key)) secrets.Add(key, options.SecretResolver?.Invoke(key));
            }
        }

        using var client = GuaTestingNative.gua_testing_loopback_v1(port);
        if (client.IsInvalid) throw new InvalidOperationException("Could not create the Testing connection.");
        using var cancel = GuaTestingNative.gua_testing_cancel_create();
        if (cancel.IsInvalid) throw new OutOfMemoryException();
        using var registration = cancellationToken.Register(cancel.Request);
        using var result = await Task.Run(() => GuaTestingNative.gua_testing_replay_v1(
            client, recordingJson, settings, JsonSerializer.Serialize(secrets), cancel)).ConfigureAwait(false);
        return Report(result);
    }

    private static int Milliseconds(TimeSpan duration) =>
        duration > TimeSpan.Zero && duration.TotalMilliseconds <= int.MaxValue
            ? (int)Math.Ceiling(duration.TotalMilliseconds) : throw new ArgumentOutOfRangeException(nameof(duration));

    private static GuaNativeReplayResult Report(GuaTestingNative.Result result) =>
        new((GuaReplayStatus)result.Status, JsonSerializer.Deserialize<JsonElement>(result.Json()));
}
