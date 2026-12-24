using System.Runtime.InteropServices;
using Gua.Core;

namespace Gua.Runtime;

public readonly record struct GuaGameTick(ulong Tick, uint DeltaMicroseconds)
{
    public double DeltaSeconds => DeltaMicroseconds / 1000000.0;
}

public sealed partial class GuaRuntime
{
    private Action<GuaGameTick>? gameTimeTick;
    public bool HasGameTimeBinding => gameTimeTick is not null;

    /// <summary>Host opt-in on the game thread. Call PumpGameTime after applying input
    /// and publish a semantic frame after the tick callbacks return.</summary>
    public void BindGameTime(GuaGameTimeOptions options, Action<GuaGameTick> tick,
        bool paused = false, double scale = 1)
    {
        ThrowIfDisposed();
        if (options is null) throw new ArgumentNullException(nameof(options));
        if (tick is null) throw new ArgumentNullException(nameof(tick));
        var policy = new Native.GameTimeConfig {
            Size = (uint)Marshal.SizeOf<Native.GameTimeConfig>(), Scopes = options.Scope,
            Controls = options.Controls, TickUs = options.TickMicroseconds, MaxTicks = options.MaxStepTicks,
            MaxLease = options.MaxLeaseMilliseconds, MinScale = options.MinScale, MaxScale = options.MaxScale,
        };
        CheckGameTime(Native.gua_runtime_bind_game_time_v1(_handle, in policy, paused ? 1 : 0, scale));
        gameTimeTick = tick;
    }

    public void UnbindGameTime()
    {
        ThrowIfDisposed();
        if (gameTimeTick is null) return;
        CheckGameTime(Native.UnbindGameTime(_handle, 0, 0, 1));
        gameTimeTick = null;
    }

    /// <summary>A game-owned write always ends an active test session, even for equal values.</summary>
    public void SetHostGameTime(bool paused, double scale)
    {
        ThrowIfDisposed();
        CheckGameTime(Native.gua_runtime_set_host_game_time_v1(_handle, paused ? 1 : 0, scale));
    }

    /// <summary>Drain at most 64 fixed ticks per pump. Callback failure faults the
    /// binding, reports the partial count and initiates owner cleanup.</summary>
    public int PumpGameTime()
    {
        ThrowIfDisposed();
        var count = 0;
        if (gameTimeTick is null) return count;
        var tick = new Native.GameTick { Size = (uint)Marshal.SizeOf<Native.GameTick>() };
        while (count < 64 && gameTimeTick is { } apply &&
            Native.gua_runtime_consume_game_tick_v1(_handle, ref tick) != 0)
        {
            var success = false;
            try
            {
                apply(new(tick.Index, tick.DeltaUs));
                success = true;
                ++count;
            }
            finally
            {
                if (_handle != 0 && Native.gua_runtime_complete_game_tick_v1(_handle, tick.Token, success ? 1 : 0) == 0 && success)
                    throw new InvalidOperationException("Stale game tick token.");
            }
        }
        return count;
    }

    public GuaGameTimeStatus GetGameTime() =>
        GameTime(0, ObservationProfile, GuaGameTimeCommand.Read, 0, 0, 0);

    internal GuaGameTimeStatus GameTime(ulong owner, GuaObservationProfile profile, GuaGameTimeCommand command,
        ulong guard, uint count, double scale)
    {
        ThrowIfDisposed();
        var state = new Native.GameTimeStatus { Size = (uint)Marshal.SizeOf<Native.GameTimeStatus>() };
        try { CheckGameTime(Native.gua_runtime_game_time_command_v1(_handle, owner, (int)profile,
            (int)command, guard, count, scale, ref state)); }
        catch (EntryPointNotFoundException) { throw new NotSupportedException("The loaded runtime does not support game time."); }
        var c = state.Config;
        return new(new(c.TickUs, c.Scopes, c.Controls, c.MaxTicks, c.MaxLease, c.MinScale, c.MaxScale),
            state.Epoch, state.ControlId, state.Controlled != 0, state.Owned != 0, state.Paused != 0, state.Scale,
            state.Tick, state.TimeUs, state.StepId, state.StepState, state.Requested, state.Advanced, state.PublishedFrame,
            state.LastEnd, state.Restored != 0, state.Cleanup, state.Faulted != 0);
    }

    private static void CheckGameTime(int result)
    {
        if (result == 1) return;
        throw result switch {
            -1 => new NotSupportedException("Game time operation is not supported by this host."),
            -2 => new UnauthorizedAccessException("Game time operation denied."),
            -3 => new ArgumentException("Invalid game time arguments or host limits."),
            -4 => new InvalidOperationException("Game time or input work is pending."),
            -5 => new InvalidOperationException("Game time session is stale."),
            -6 => new InvalidOperationException("Operation is invalid in the current game time state."),
            _ => new InvalidOperationException("Game time host processing failed."),
        };
    }
}

internal static unsafe partial class Native
{
    [StructLayout(LayoutKind.Sequential)]
    internal struct GameTimeConfig
    {
        internal uint Size;
        internal GuaGameTimeScope Scopes;
        internal GuaGameTimeControls Controls;
        internal uint TickUs, MaxTicks, MaxLease;
        internal double MinScale, MaxScale;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct GameTick
    {
        internal uint Size, DeltaUs;
        internal ulong Token, Index;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct GameTimeStatus
    {
        internal uint Size;
        internal GameTimeConfig Config;
        internal ulong Epoch, ControlId, Tick, TimeUs, StepId, PublishedFrame;
        internal double Scale;
        internal uint Paused, Controlled, Owned, Requested, Advanced;
        internal GuaStepState StepState;
        internal GuaGameTimeEnd LastEnd;
        internal uint Restored;
        internal GuaGameTimeCleanup Cleanup;
        internal uint Faulted;
    }
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gua_runtime_bind_game_time_v1(nint runtime, in GameTimeConfig config, int paused, double scale);
    [DllImport(Library, EntryPoint = "gua_runtime_bind_game_time_v1", CallingConvention = CallingConvention.Cdecl)]
    internal static extern int UnbindGameTime(nint runtime, nint config, int paused, double scale);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gua_runtime_set_host_game_time_v1(nint runtime, int paused, double scale);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gua_runtime_consume_game_tick_v1(nint runtime, ref GameTick tick);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gua_runtime_complete_game_tick_v1(nint runtime, ulong token, int succeeded);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern int gua_runtime_game_time_command_v1(nint runtime, ulong owner, int profile, int command,
        ulong guard, uint count, double scale, ref GameTimeStatus status);
}
