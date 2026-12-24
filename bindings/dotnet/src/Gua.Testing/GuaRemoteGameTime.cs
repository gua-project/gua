using System.Net.WebSockets;
using System.Text.Json;
using Gua.Core;
using Json.Schema;

namespace Gua.Testing;

public sealed partial class GuaRemoteGuardedSession
{
    private readonly bool gameTimeSupported;

    /// <summary>Share the guarded input connection. An uncertain exchange
    /// closes this owner and is never retried on a replacement connection.</summary>
    public GuaGameTimeStatus GameTime(GuaGameTimeCommand command = GuaGameTimeCommand.Read,
        ulong guard = 0, uint count = 0, double scale = 0) =>
        GameTimeAsync(command, guard, count, scale).GetAwaiter().GetResult();

    public async Task<GuaGameTimeStatus> GameTimeAsync(GuaGameTimeCommand command = GuaGameTimeCommand.Read,
        ulong guard = 0, uint count = 0, double scale = 0, CancellationToken cancellationToken = default)
    {
        if (!gameTimeSupported) throw new NotSupportedException("The bridge has no game-time provider.");
        if ((command == GuaGameTimeCommand.Read ? guard != 0 : guard is 0 or > 9007199254740991UL) ||
            (command is GuaGameTimeCommand.Step or GuaGameTimeCommand.Acquire ? count == 0 : count != 0) ||
            (command == GuaGameTimeCommand.Slow ? !(scale > 0 && scale < 1) : scale != 0))
            throw new ArgumentException("Invalid game time arguments.");
        object request = command switch {
            GuaGameTimeCommand.Read => new { type = "get_game_time" },
            GuaGameTimeCommand.Acquire => new { type = "game_time_acquire", expectedSessionEpoch = guard, leaseMs = count },
            GuaGameTimeCommand.Pause => new { type = "game_time_pause", controlId = guard },
            GuaGameTimeCommand.Resume => new { type = "game_time_resume", controlId = guard },
            GuaGameTimeCommand.Step => new { type = "game_time_step", controlId = guard, ticks = count },
            GuaGameTimeCommand.Slow => new { type = "game_time_slow", controlId = guard, scale },
            GuaGameTimeCommand.Normal => new { type = "game_time_normal", controlId = guard },
            GuaGameTimeCommand.Release => new { type = "game_time_release", controlId = guard },
            _ => throw new ArgumentOutOfRangeException(nameof(command)),
        };
        if (closed) throw new ObjectDisposedException(nameof(GuaRemoteGuardedSession));
        try
        {
            // requestGate is shared with guarded input. Waiting for that gate,
            // sending and receiving all consume the same cancellation budget.
            var state = await context.GameTimeRequestAsync(request, generation, cancellationToken).ConfigureAwait(false);
            var correlated = command switch
            {
                GuaGameTimeCommand.Read => true,
                GuaGameTimeCommand.Acquire => state.Owned && state.SessionEpoch == guard &&
                    state.StepState == GuaStepState.Idle && !state.Faulted,
                GuaGameTimeCommand.Release => !state.Controlled && state.ControlId == guard &&
                    state.LastEnd == GuaGameTimeEnd.Released && state.Restored,
                _ => state.Owned && state.ControlId == guard,
            };
            if (!correlated) throw new InvalidDataException("Uncorrelated game time response.");
            return state;
        }
        catch (GuaRemoteDispatchRejectedException) { throw; }
        catch (OperationCanceledException error) when (!cancellationToken.IsCancellationRequested)
        {
            Close();
            throw new TimeoutException("Game time request timed out.", error);
        }
        catch { Close(); throw; }
    }
}

public sealed partial class GuaWebSocketContext
{
    private static readonly Lazy<JsonSchema> GameTimeSchema = new(() =>
        JsonSchema.FromText(GuaDistribution.ReadSchema("game-time-v1.schema.json")));

    internal async Task<GuaGameTimeStatus> GameTimeRequestAsync(object request, long generation, CancellationToken cancellationToken)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        deadline.CancelAfter(requestTimeout);
        await requestGate.WaitAsync(deadline.Token).ConfigureAwait(false);
        try
        {
            if (disposed || socket?.State != WebSocketState.Open || generation != connectionGeneration)
                throw new InvalidOperationException("Game time belongs to an inactive connection.");
            var root = await RequestConnectedAsync<JsonElement>(request, deadline.Token, strictEnvelope: true).ConfigureAwait(false);
            RequireDistinctFields(root);
            if (!GameTimeSchema.Value.Evaluate(root).IsValid) throw new InvalidDataException("Invalid game time response.");
            bool Flag(string name) => root.GetProperty(name).GetBoolean();
            uint Count(string name) => root.GetProperty(name).GetUInt32();
            ulong Id(string name) => root.GetProperty(name).GetUInt64();
            T State<T>(string name) where T : struct => Enum.Parse<T>(root.GetProperty(name).GetString()!, true);
            var scopes = (Flag("gameLogic") ? GuaGameTimeScope.GameLogic : 0) |
                (Flag("physics") ? GuaGameTimeScope.Physics : 0) | (Flag("timers") ? GuaGameTimeScope.Timers : 0);
            var controls = (Flag("canPause") ? GuaGameTimeControls.Pause : 0) | (Flag("canResume") ? GuaGameTimeControls.Resume : 0) |
                (Flag("canStep") ? GuaGameTimeControls.Step : 0) | (Flag("canScale") ? GuaGameTimeControls.Scale : 0);
            var options = new GuaGameTimeOptions(Count("tickUs"), scopes, controls, Count("maxStepTicks"),
                Count("maxLeaseMs"), root.GetProperty("minScale").GetDouble(), root.GetProperty("maxScale").GetDouble());
            var result = new GuaGameTimeStatus(options, Id("sessionEpoch"), Id("controlId"), Flag("controlled"),
                Flag("owned"), Flag("paused"), root.GetProperty("scale").GetDouble(), Id("tick"), Id("gameTimeUs"),
                Id("stepId"), State<GuaStepState>("stepState"), Count("requestedTicks"), Count("advancedTicks"),
                Id("publishedFrame"), State<GuaGameTimeEnd>("lastEnd"), Flag("restored"),
                State<GuaGameTimeCleanup>("cleanup"), Flag("faulted"));
            if (controls == 0 || options.MinScale > options.MaxScale || result.RequestedTicks > options.MaxStepTicks ||
                result.AdvancedTicks > result.RequestedTicks || checked(result.Tick * options.TickMicroseconds) != result.GameTimeMicroseconds ||
                result.StepState == GuaStepState.Pending && result.AdvancedTicks >= result.RequestedTicks ||
                result.StepState is GuaStepState.Publishing or GuaStepState.Completed && result.AdvancedTicks != result.RequestedTicks)
                throw new InvalidDataException("Inconsistent game time response.");
            deadline.Token.ThrowIfCancellationRequested();
            return result;
        }
        catch (RemoteCommandRejectedException error) { throw new GuaRemoteDispatchRejectedException(error.Message); }
        finally { requestGate.Release(); }
    }
}
