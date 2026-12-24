using Gua.Core;
using Gua.Runtime;
using Gua.Testing;
using Gua.Testing.Recording;
using NUnit.Framework;
using System.Text.Json;

namespace Gua.Visual.Tests;

public sealed partial class TimedSegmentTests
{
    private static GuaTimedSegment FixedPlan() => new(1, 240, 0, 3000, 500, [
        new(0, GuaGameInputKind.Keyboard, GuaGameInputOperation.Down, "KeyD"),
        new(0, GuaGameInputKind.Keyboard, GuaGameInputOperation.Press, "Space"),
        new(200, GuaGameInputKind.Keyboard, GuaGameInputOperation.Up, "KeyD"),
    ], GuaSegmentClock.Simulation);

    [TestCase(false)]
    [TestCase(true)]
    public async Task SimulationCompletesEachInputBatchBeforeCrossingItsBoundary(bool initiallyPaused)
    {
        using var runtime = new GuaRuntime();
        runtime.EnableGameInput(GuaGameInputCapabilities.Keyboard, () => { });
        var held = false;
        var ticks = new List<(ulong Index, bool Held)>();
        var applied = new List<(GuaGameInputOperation Operation, int Tick, ulong Id)>();
        runtime.BindGameTime(new(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.All, MaxStepTicks: 3),
            tick => ticks.Add((tick.Tick, held)), initiallyPaused, .8);
        var clock = new FakeRealtime();
        var host = new GuaRuntimeSegmentHost(runtime, true);
        GuaGameInputRequest? delayed = null;
        var chunks = new List<int>();
        var premature = false;
        clock.OnDelay = () =>
        {
            if (delayed is { } previous)
            {
                runtime.CompleteGameInput(previous, true);
                delayed = null;
            }
            while (runtime.TryConsumeGameInput(out var input))
            {
                applied.Add((input.Operation, ticks.Count, input.RequestId));
                if (input.Operation == GuaGameInputOperation.Down) { held = true; delayed = input; continue; }
                if (input.Operation is GuaGameInputOperation.Up or GuaGameInputOperation.ReleaseAll) held = false;
                runtime.CompleteGameInput(input, true);
            }
            var count = runtime.PumpGameTime();
            if (count != 0) chunks.Add(count);
            if (delayed != null && count != 0) premature = true;
            runtime.BeginFrame("fixture");
            runtime.EndFrame();
        };
        var result = await GuaTimedSegmentReplay.ReplayAsync(host, FixedPlan(), realtime: clock);
        Assert.That(result.Outcome, Is.EqualTo(GuaSegmentOutcome.Succeeded), result.FailureCode);
        Assert.That(result.CleanupSucceeded && result.NeutralConfirmed, Is.True);
        Assert.That(host.OwnerId, Is.Null);
        Assert.That(result.Clock, Is.EqualTo(GuaSegmentClock.Simulation));
        Assert.That(result.SimulationScope, Is.EqualTo("game_time_v1 GameLogic (20000 us)"));
        Assert.That(premature, Is.False);
        Assert.That(chunks, Is.EqualTo(new[] { 3, 3, 3, 1, 2 }));
        Assert.That(ticks, Is.EqualTo(Enumerable.Range(1, 12).Select(i => ((ulong)i, i <= 10))));
        Assert.That(applied.Select(a => (a.Operation, a.Tick)), Is.EqualTo(new[] {
            (GuaGameInputOperation.Down, 0), (GuaGameInputOperation.Press, 0),
            (GuaGameInputOperation.Up, 10), (GuaGameInputOperation.ReleaseAll, 12) }));
        Assert.That(result.Inputs, Has.Count.EqualTo(3));
        Assert.That(result.Inputs.Select(i => i.RequestId), Is.EqualTo(applied.Take(3).Select(a => a.Id)));
        Assert.That(result.Inputs.Select(i => i.RequestId), Is.Unique);
        Assert.That(result.Inputs.All(i => i.RequestId > 0 && i.ResultReceivedMilliseconds.HasValue &&
            i.Succeeded == true && i.ErrorCode == 0 && i.HostAppliedMilliseconds is null), Is.True);
        Assert.That(result.ApplicationTimingConfirmed, Is.False);
        var end = runtime.GetGameTime();
        Assert.That((end.Tick, end.GameTimeMicroseconds, end.Paused, end.Scale, end.Restored, end.Controlled),
            Is.EqualTo((12UL, 240000UL, initiallyPaused, .8, true, false)));
        Assert.That(result.Inputs[2].SentMilliseconds, Is.LessThan(200));
        var directory = Directory.CreateTempSubdirectory("gua-simulation-");
        try
        {
            using var trace = new GuaTraceSession(new() { OutputDirectory = directory.FullName, SavePolicy = GuaTraceSavePolicy.Always });
            var stepId = trace.BeginStep(GuaTraceStepKind.Action, "simulation");
            Assert.That(GuaRecordingTrace.AttachTimedResult(trace, stepId, result), Is.True);
            trace.EndStep(stepId, GuaTraceOutcome.Passed);
            Assert.That(await trace.CompleteAsync(GuaTraceOutcome.Passed), Is.True);
            var path = Directory.GetFiles(Path.Combine(trace.ArtifactPath, "attachments"), "*.json").Single();
            using var attachment = JsonDocument.Parse(File.ReadAllText(path));
            var evidence = attachment.RootElement.GetProperty("result");
            Assert.That(evidence.GetProperty("simulationScope").GetString(), Is.EqualTo(result.SimulationScope));
            Assert.That(evidence.GetProperty("inputs").GetArrayLength(), Is.EqualTo(3));
            var release = evidence.GetProperty("inputs")[2];
            Assert.That(release.GetProperty("scheduledMilliseconds").GetInt64(), Is.EqualTo(200));
            Assert.That(release.GetProperty("sentMilliseconds").GetDouble(), Is.EqualTo(result.Inputs[2].SentMilliseconds));
            Assert.That(release.GetProperty("hostAppliedMilliseconds").ValueKind, Is.EqualTo(JsonValueKind.Null));
        }
        finally { directory.Delete(recursive: true); }
    }

    [Test]
    public void SimulationRefusesUnsupportedContractsBeforeDispatchOrAcquisition()
    {
        using var runtime = new GuaRuntime();
        runtime.EnableGameInput(GuaGameInputCapabilities.Keyboard, () => { });
        var host = new GuaRuntimeSegmentHost(runtime, true);
        var plan = FixedPlan();
        void Reject(GuaTimedSegment invalid)
        {
            Assert.ThrowsAsync<NotSupportedException>(() => GuaTimedSegmentReplay.ReplayAsync(host, invalid));
            Assert.That(host.OwnerId, Is.Null);
            Assert.That(runtime.TryConsumeGameInput(out _), Is.False);
        }
        Reject(plan);
        runtime.BindGameTime(new(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.Step),
            _ => Assert.Fail("Preflight advanced the host."));
        Reject(plan); // running with no pause permission
        runtime.SetHostGameTime(true, .6);
        Reject(plan with { DurationMilliseconds = 241 });
        Reject(plan with { Inputs = [plan.Inputs[0], plan.Inputs[2] with { OffsetMilliseconds = 199 }] });
        Reject(plan with { RequireSameTickApplication = true });
        Reject(plan with { RequireApplicationTimes = true });
        Reject(plan with { CleanupTimeoutMilliseconds = 30000 });
        var end = runtime.GetGameTime();
        Assert.That((end.ControlId, end.Tick, end.Paused, end.Scale), Is.EqualTo((0UL, 0UL, true, .6)));
    }

    [TestCase(true)]
    [TestCase(false)]
    public async Task StalledSimulationAbortsBeforeCleanupUsingRealDeadlineOrCancellation(bool cancel)
    {
        using var runtime = new GuaRuntime();
        using var cancellation = new CancellationTokenSource();
        runtime.EnableGameInput(GuaGameInputCapabilities.Keyboard, () => { });
        runtime.BindGameTime(new(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.All),
            _ => Assert.Fail("An aborted step must not reach a later pump."), true, .7);
        var host = new GuaRuntimeSegmentHost(runtime, true);
        var clock = new FakeRealtime();
        var sawPending = false;
        var releases = 0;
        clock.OnDelay = () =>
        {
            while (runtime.TryConsumeGameInput(out var input))
            {
                if (input.Operation == GuaGameInputOperation.ReleaseAll) ++releases;
                runtime.CompleteGameInput(input, true);
            }
            if (runtime.GetGameTime().StepState != GuaStepState.Pending) return;
            sawPending = true;
            if (cancel) cancellation.Cancel();
            else clock.Milliseconds = 3001;
        };
        var result = await GuaTimedSegmentReplay.ReplayAsync(host, FixedPlan(),
            cancellationToken: cancellation.Token, realtime: clock);
        Assert.That(sawPending, Is.True);
        Assert.That(releases, Is.EqualTo(1));
        Assert.That(result.Outcome, Is.EqualTo(cancel ? GuaSegmentOutcome.Cancelled : GuaSegmentOutcome.TimedOut));
        Assert.That(result.FailureCode, Is.EqualTo(cancel ? "caller-cancelled" : "execution-timeout"));
        Assert.That(result.CleanupSucceeded && result.NeutralConfirmed, Is.True);
        Assert.That(result.Inputs, Has.Count.EqualTo(3));
        Assert.That(result.Inputs[2].RequestId, Is.Null);
        Assert.That(runtime.PumpGameTime(), Is.Zero);
        var end = runtime.GetGameTime();
        Assert.That((end.StepState, end.AdvancedTicks, end.Controlled, end.Restored, end.Paused, end.Scale),
            Is.EqualTo((GuaStepState.Aborted, 0u, false, true, true, .7)));
    }
}
