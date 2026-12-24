using System.Diagnostics;

namespace Gua.Core;

[Flags]
public enum GuaGameTimeScope : uint { GameLogic = 1, Timers = 2, Physics = 4 }
[Flags]
public enum GuaGameTimeControls : uint { Pause = 1, Resume = 2, Step = 4, Scale = 8, All = 15 }
public enum GuaGameTimeCommand { Read, Acquire, Pause, Resume, Step, Slow, Normal, Release }
public enum GuaStepState { Idle, Pending, Publishing, Completed, Aborted }
public enum GuaGameTimeEnd { None, Released, Disconnected, Expired, Reset, TakenOver, Revoked, TickFailed, InputExpired }
public enum GuaGameTimeCleanup { None, Pending, Confirmed, Failed }

/// <summary>Only subsystems advanced by the registered fixed tick belong in Scope.</summary>
public sealed record GuaGameTimeOptions(uint TickMicroseconds, GuaGameTimeScope Scope, GuaGameTimeControls Controls,
    uint MaxStepTicks = 100, uint MaxLeaseMilliseconds = 30000, double MinScale = 0.1, double MaxScale = 0.9);

public sealed record GuaGameTimeStatus(GuaGameTimeOptions Options, ulong SessionEpoch, ulong ControlId,
    bool Controlled, bool Owned, bool Paused, double Scale, ulong Tick, ulong GameTimeMicroseconds,
    ulong StepId, GuaStepState StepState, uint RequestedTicks, uint AdvancedTicks, ulong PublishedFrame,
    GuaGameTimeEnd LastEnd, bool Restored, GuaGameTimeCleanup Cleanup, bool Faulted);

/// <summary>One existing input owner, local or on a dedicated bridge connection.</summary>
public interface IGuaGameTimeSession
{
    GuaGameTimeStatus GameTime(GuaGameTimeCommand command = GuaGameTimeCommand.Read,
        ulong guard = 0, uint count = 0, double scale = 0);
}

/// <summary>For sessions with a transport wait. Disposal must interrupt pending
/// requests and relinquish the dedicated input owner without another exchange.</summary>
public interface IGuaAsyncGameTimeSession : IGuaGameTimeSession, IDisposable
{
    Task<GuaGameTimeStatus> GameTimeAsync(GuaGameTimeCommand command = GuaGameTimeCommand.Read,
        ulong guard = 0, uint count = 0, double scale = 0, CancellationToken cancellationToken = default);
}

public static class GuaGameTimeExtensions
{
    public static GuaGameTimeControl AcquireGameTime(this IGuaGameTimeSession session, uint leaseMilliseconds,
        ulong? expectedSessionEpoch = null)
    {
        if (session is null) throw new ArgumentNullException(nameof(session));
        var epoch = expectedSessionEpoch ?? session.GameTime().SessionEpoch;
        var acquired = session.GameTime(GuaGameTimeCommand.Acquire, epoch, leaseMilliseconds);
        if (!acquired.Owned || !acquired.Controlled || acquired.SessionEpoch != epoch || acquired.ControlId == 0 ||
            acquired.Faulted || acquired.StepState != GuaStepState.Idle || acquired.LastEnd != GuaGameTimeEnd.None ||
            acquired.Restored || acquired.Cleanup != GuaGameTimeCleanup.None)
            throw new InvalidDataException("Game time acquisition was not confirmed.");
        return new GuaGameTimeControl(session, acquired);
    }
}

/// <summary>Use the same input session for dispatch. Wait for its successful input
/// completions before StepAsync. Dispose the control before the input owner.</summary>
public sealed class GuaGameTimeControl : IDisposable
{
    private readonly IGuaGameTimeSession session;
    private bool released;
    private ulong lastStepId;
    internal GuaGameTimeControl(IGuaGameTimeSession session, GuaGameTimeStatus acquired)
    { this.session = session; Acquired = acquired; lastStepId = acquired.StepId; }
    public GuaGameTimeStatus Acquired { get; }
    public GuaGameTimeStatus Status => Owned(session.GameTime());
    public GuaGameTimeStatus Pause() => Command(GuaGameTimeCommand.Pause);
    public GuaGameTimeStatus Resume() => Command(GuaGameTimeCommand.Resume);
    public GuaGameTimeStatus SlowMotion(double scale) => Command(GuaGameTimeCommand.Slow, scale: scale);
    public GuaGameTimeStatus NormalSpeed() => Command(GuaGameTimeCommand.Normal);
    public GuaGameTimeStatus BeginStep(uint ticks) => Command(GuaGameTimeCommand.Step, ticks);

    private GuaGameTimeStatus Command(GuaGameTimeCommand command, uint count = 0, double scale = 0)
    {
        if (released) throw new ObjectDisposedException(nameof(GuaGameTimeControl));
        return Confirm(session.GameTime(command, Acquired.ControlId, count, scale), command, count, scale);
    }

    private GuaGameTimeStatus Confirm(GuaGameTimeStatus status, GuaGameTimeCommand command, uint count, double scale)
    {
        Owned(status);
        var confirmed = command switch
        {
            GuaGameTimeCommand.Pause => status.Paused,
            GuaGameTimeCommand.Resume => !status.Paused,
            GuaGameTimeCommand.Slow => !status.Paused && status.Scale == scale &&
                scale >= status.Options.MinScale && scale <= status.Options.MaxScale,
            GuaGameTimeCommand.Normal => !status.Paused && status.Scale == 1,
            GuaGameTimeCommand.Step => ValidReceipt(status) && status.RequestedTicks == count &&
                status.StepId > lastStepId,
            _ => false,
        };
        if (!confirmed)
        {
            Interrupt();
            throw new InvalidDataException("Game time command was not confirmed.");
        }
        if (command == GuaGameTimeCommand.Step) lastStepId = status.StepId;
        return status;
    }

    private GuaGameTimeStatus Owned(GuaGameTimeStatus status)
    {
        if (status.Owned && status.ControlId == Acquired.ControlId &&
            (status.SessionEpoch != Acquired.SessionEpoch || status.Options != Acquired.Options))
        {
            Interrupt();
            throw new InvalidDataException("Game time response does not match the acquisition.");
        }
        if (!status.Owned || !status.Controlled || status.ControlId != Acquired.ControlId || status.Faulted ||
            status.LastEnd != GuaGameTimeEnd.None || status.Restored || status.Cleanup != GuaGameTimeCleanup.None)
            throw new InvalidOperationException("Game time control lost. Inspect the session's recovery status.");
        return status;
    }

    private void Interrupt()
    {
        if (released) return;
        try
        {
            // A release round trip can itself block. An uncertain remote owner
            // must not be reused or reconnected after the caller's deadline.
            if (session is IGuaAsyncGameTimeSession remote) { released = true; remote.Dispose(); }
            else Release();
        }
        catch { /* Preserve the primary error. Host-side expiry remains active. */ }
    }

    private Task<GuaGameTimeStatus> ExchangeAsync(GuaGameTimeCommand command, ulong guard, uint count,
        CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        return session is IGuaAsyncGameTimeSession remote
            ? remote.GameTimeAsync(command, guard, count, cancellationToken: token)
            : Task.FromResult(session.GameTime(command, guard, count));
    }

    /// <summary>Poll only the accepted step. An interrupted wait relinquishes the lease.
    /// A tick already handed to the game may still finish.</summary>
    public async Task<GuaGameTimeStatus> StepAsync(uint ticks, TimeSpan timeout, CancellationToken cancellationToken = default)
    {
        if (timeout <= TimeSpan.Zero) throw new ArgumentOutOfRangeException(nameof(timeout));
        if (released) throw new ObjectDisposedException(nameof(GuaGameTimeControl));
        var watch = Stopwatch.StartNew();
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        if (timeout.TotalMilliseconds <= int.MaxValue) deadline.CancelAfter(timeout);
        var accepted = false;
        try
        {
            var queued = await ExchangeAsync(GuaGameTimeCommand.Step, Acquired.ControlId, ticks, deadline.Token)
                .ConfigureAwait(false);
            accepted = true;
            Confirm(queued, GuaGameTimeCommand.Step, ticks, 0);
            while (true)
            {
                if (watch.Elapsed >= timeout) throw new TimeoutException("Game step did not finish in time.");
                var state = Owned(await ExchangeAsync(GuaGameTimeCommand.Read, 0, 0, deadline.Token).ConfigureAwait(false));
                deadline.Token.ThrowIfCancellationRequested();
                if (watch.Elapsed >= timeout) throw new TimeoutException("Game step did not finish in time.");
                if (state.StepId != queued.StepId || state.RequestedTicks != ticks || !state.Paused ||
                    state.StepState is GuaStepState.Idle or GuaStepState.Aborted)
                    throw new InvalidDataException("The game step was interrupted or replaced.");
                if (state.StepState == GuaStepState.Completed)
                {
                    if (!IsCompletedStep(queued, state)) throw new InvalidDataException("Incorrect game step completion.");
                    return state;
                }
                await Task.Delay(1, deadline.Token).ConfigureAwait(false);
            }
        }
        catch (Exception error) when (accepted || deadline.IsCancellationRequested ||
            error is InvalidDataException or TimeoutException or OperationCanceledException)
        {
            Interrupt();
            cancellationToken.ThrowIfCancellationRequested();
            if (deadline.IsCancellationRequested) throw new TimeoutException("Game step did not finish in time.", error);
            throw;
        }
    }

    private static bool ValidReceipt(GuaGameTimeStatus receipt) =>
        receipt.Owned && receipt.Controlled && receipt.Paused && !receipt.Faulted &&
        receipt.StepState == GuaStepState.Pending && receipt.StepId > 0 && receipt.PublishedFrame == 0 &&
        receipt.RequestedTicks > 0 && receipt.RequestedTicks <= receipt.Options.MaxStepTicks && receipt.AdvancedTicks == 0;

    public static bool IsCompletedStep(GuaGameTimeStatus receipt, GuaGameTimeStatus state) =>
        ValidReceipt(receipt) && state.Owned && state.Controlled && state.Paused && !state.Faulted &&
        state.StepState == GuaStepState.Completed && state.Scale == receipt.Scale &&
        state.StepId == receipt.StepId && state.ControlId == receipt.ControlId && state.SessionEpoch == receipt.SessionEpoch &&
        state.PublishedFrame > 0 && state.RequestedTicks == receipt.RequestedTicks && state.AdvancedTicks == receipt.RequestedTicks &&
        state.Tick == checked(receipt.Tick + receipt.RequestedTicks) && state.Options == receipt.Options &&
        state.GameTimeMicroseconds == checked(receipt.GameTimeMicroseconds + (ulong)receipt.RequestedTicks * receipt.Options.TickMicroseconds);

    public GuaGameTimeStatus Release()
    {
        if (released) throw new ObjectDisposedException(nameof(GuaGameTimeControl));
        released = true;
        var status = session.GameTime(GuaGameTimeCommand.Release, Acquired.ControlId);
        if (status.ControlId != Acquired.ControlId || status.SessionEpoch != Acquired.SessionEpoch || status.Controlled ||
            status.Owned || status.Cleanup is not (GuaGameTimeCleanup.Pending or GuaGameTimeCleanup.Confirmed) ||
            !status.Restored || status.LastEnd != GuaGameTimeEnd.Released ||
            status.Scale != Acquired.Scale || status.Paused != Acquired.Paused)
            throw new InvalidDataException("Game time restoration was not confirmed.");
        return status;
    }

    public void Dispose()
    {
        if (released) return;
        try { Release(); }
        catch (ObjectDisposedException) when (session is IGuaAsyncGameTimeSession)
        {
            // An uncertain exchange already closed this owner. Do not mask
            // its transport error with a second failure from the using scope.
        }
    }
}
