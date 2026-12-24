using System.Diagnostics;
using System.Text.Json;
using Gua.Core;
using Gua.Testing;
using NUnit.Framework;

namespace Gua.Integration;

// Shared by Godot, Unity and Stride. "Position" is the engine object's X
// coordinate, not the controller's clock, tick index or request count.
internal static class GameTimeScenario
{
    private static readonly TimeSpan Limit = TimeSpan.FromSeconds(6);

    internal static async Task Run(IGuaContext context, Func<GuaRemoteGuardedSession> connect, bool enabled)
    {
        if (!enabled)
        {
            var version = context.GetVersion();
            Assert.That(version.Capabilities, Does.Not.Contain("game_time_v1"));
            using var normal = connect();
            Assert.Throws<NotSupportedException>(() => normal.AcquireGameTime(5000));
            var frame = context.GetContextStatus().FrameSequence;
            await Until(() => context.GetContextStatus().FrameSequence > frame, "ordinary frame after rejection");
            return;
        }
        await Until(() => context.GetVersion().Capabilities.Contains("game_time_v1") &&
            context.GetVersion().Capabilities.Contains("semantic_game_input_v1") &&
            context.GetUiTreeJson().Contains("Position 0"), "simulation fixture");
        using var observer = connect();
        var initial = observer.GameTime();
        Assert.That(initial.Options, Is.EqualTo(new GuaGameTimeOptions(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.All)));
        Assert.That((initial.Tick, initial.GameTimeMicroseconds, initial.Paused, initial.Scale, initial.Controlled),
            Is.EqualTo((0UL, 0UL, true, .8, false)));
        var ids = new HashSet<ulong>();
        async Task Input(GuaRemoteGuardedSession session, bool held)
        {
            using var map = JsonDocument.Parse(session.GetGameInputActionsJson());
            var root = map.RootElement;
            Assert.That(root.GetProperty("sessionEpoch").GetUInt64(), Is.EqualTo(initial.SessionEpoch));
            Assert.That(root.GetProperty("actions").EnumerateArray().Count(action =>
                action.GetProperty("id").GetString() == "right" && action.GetProperty("holdable").GetBoolean()), Is.EqualTo(1));
            var guard = new GuaDispatchGuard(initial.SessionEpoch, GuaObservationProfile.Debug,
                root.GetProperty("revision").GetUInt64(), session.SourceId);
            var request = held ? new GuaRemoteGameInputRequest("set_game_input_action", "right", true) :
                new GuaRemoteGameInputRequest("release_game_input_action", "right");
            var sent = session.SendGameInput(guard, request);
            Assert.That(sent.State, Is.EqualTo(GuaRemoteDispatchState.Enqueued), sent.Error);
            Assert.That(sent.RequestId, Is.Positive);
            Assert.That(ids.Add(sent.RequestId!.Value), Is.True);
            await Until(() => session.Poll(sent).State != GuaRemoteDispatchState.Enqueued, "input completion");
            Assert.That(sent.State, Is.EqualTo(GuaRemoteDispatchState.Completed), sent.Error);
            var receipt = sent.Completion!.Value;
            Assert.That(receipt.GetProperty("requestId").GetUInt64(), Is.EqualTo(sent.RequestId));
            Assert.That(receipt.GetProperty("succeeded").GetBoolean(), Is.True, receipt.GetRawText());
            Assert.That(receipt.GetProperty("errorCode").GetInt32(), Is.Zero);
        }

        ulong Position(int x)
        {
            using var tree = JsonDocument.Parse(context.GetUiTreeJson());
            var root = tree.RootElement;
            Assert.That(root.GetProperty("sessionEpoch").GetUInt64(), Is.EqualTo(initial.SessionEpoch));
            var labels = root.GetProperty("nodes").EnumerateArray()
                .Where(n => n.TryGetProperty("text", out var t) && t.GetString()?.StartsWith("Position ", StringComparison.Ordinal) == true).ToArray();
            Assert.That(labels, Has.Length.EqualTo(1));
            Assert.That(labels[0].GetProperty("text").GetString(), Is.EqualTo("Position " + x));
            return root.GetProperty("frameSequence").GetUInt64();
        }

        using (var owner = connect())
        using (var time = owner.AcquireGameTime(15000))
        {
            var frame = Position(0);
            await Until(() => Position(0) > frame, "a fresh UI frame while stopped");
            Assert.That(Assert.Catch<InvalidOperationException>(() =>
                observer.GameTime(GuaGameTimeCommand.Resume, time.Acquired.ControlId))!.Message, Does.Contain("permission_denied"));
            Assert.That(Assert.Catch<InvalidOperationException>(() => time.BeginStep(101))!.Message, Does.Contain("invalid_request"));
            Assert.That(Assert.Catch<InvalidOperationException>(() => time.SlowMotion(.5))!.Message, Does.Contain("invalid_state"));
            Assert.That(time.Status, Is.EqualTo(time.Acquired));
            Assert.That(time.Status.Tick, Is.Zero);
            await Input(owner, true);
            var moved = await time.StepAsync(10, Limit);
            Assert.That((moved.AdvancedTicks, moved.Tick, moved.GameTimeMicroseconds, moved.Paused),
                Is.EqualTo((10u, 10UL, 200000UL, true)));
            Assert.That(Position(10), Is.GreaterThanOrEqualTo(moved.PublishedFrame));
            await Input(owner, false);
            var stopped = await time.StepAsync(2, Limit);
            Assert.That((stopped.Tick, stopped.GameTimeMicroseconds), Is.EqualTo((12UL, 240000UL)));
            Assert.That(Position(10), Is.GreaterThanOrEqualTo(stopped.PublishedFrame));
            Assert.That(time.Resume().Paused, Is.False);
            var slow = time.SlowMotion(.5);
            Assert.That((slow.Paused, slow.Scale, slow.Options.MinScale, slow.Options.MaxScale), Is.EqualTo((false, .5, .1, .9)));
            // Wall time is used only to measure the independent slow-motion rate.
            var watch = Stopwatch.StartNew();
            // No client drains the unsolicited snapshots during this interval.
            await Task.Delay(1200);
            var paused = time.Pause();
            var elapsed = watch.Elapsed.TotalSeconds;
            var rate = (paused.GameTimeMicroseconds - slow.GameTimeMicroseconds) / 1000000.0 / elapsed;
            Assert.That(rate, Is.EqualTo(.5).Within(.09));
            Assert.That(paused.Paused, Is.True);
            Position(10);
            var restored = time.Release();
            Assert.That((restored.Restored, restored.Paused, restored.Scale), Is.EqualTo((true, true, .8)));
            TestContext.WriteLine($"Step {moved.StepId}: 10 ticks, position 10, 200000 us, published frame {moved.PublishedFrame}. Released at 10. Slow rate {rate:F3}.");
        }

        // Lose the owning WebSocket with movement still held and a modified rate.
        var lost = connect();
        using (lost)
        {
            var time = lost.AcquireGameTime(15000);
            time.Resume();
            time.SlowMotion(.5);
            time.Pause();
            await Input(lost, true);
            await time.StepAsync(1, Limit);
            Position(11);
        }
        await Until(() => observer.GameTime() is { Controlled: false, Restored: true, Paused: true, Scale: .8,
            LastEnd: GuaGameTimeEnd.Disconnected, Cleanup: GuaGameTimeCleanup.Confirmed }, "disconnect restoration");

        using (var owner = connect())
        {
            var time = owner.AcquireGameTime(1000);
            await Input(owner, true);
            await Until(() => observer.GameTime() is { Controlled: false, Restored: true, Paused: true, Scale: .8,
                LastEnd: GuaGameTimeEnd.Expired, Cleanup: GuaGameTimeCleanup.Confirmed }, "unscaled lease expiry");
        }
        using (var time = observer.AcquireGameTime(5000))
        {
            var final = await time.StepAsync(2, Limit);
            Assert.That(Position(11), Is.GreaterThanOrEqualTo(final.PublishedFrame));
            TestContext.WriteLine($"Input IDs {string.Join(", ", ids)}. Disconnect and expiry restored pause and 0.8, position stayed 11.");
        }
    }

    private static async Task Until(Func<bool> ready, string condition)
    {
        var timer = Stopwatch.StartNew();
        while (!ready())
        {
            if (timer.Elapsed >= Limit) Assert.Fail("Timed out waiting for " + condition);
            await Task.Delay(10);
        }
    }
}
