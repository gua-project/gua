using System.Net;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Gua.Core;
using Gua.Runtime;
using Gua.Testing;
using NUnit.Framework;

namespace Gua.Selector.Tests;

public sealed partial class GuardedDispatchTests
{
    private static readonly GuaGameTimeOptions TimePolicy =
        new(20000, GuaGameTimeScope.GameLogic, GuaGameTimeControls.All, 10, 10000, .25, .75);

    [Test]
    public async Task GameTimeAuthenticatedOwnerUsesTheConfiguredNetworkEndpoint()
    {
        using var runtime = new GuaRuntime();
        var ticks = new List<ulong>();
        runtime.BindGameTime(TimePolicy, tick => ticks.Add(tick.Tick), true, .75);
        Frame(runtime);
        var port = Port();
        var key = Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32));
        var tls = Environment.GetEnvironmentVariable("GUA_TEST_TLS_FIXTURE_DIR");
        string? Pem(string name) => tls == null ? null : Path.Combine(tls, name);
        Assert.That(runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, port,
            Pem("leaf.pem"), Pem("leaf.key")), Is.True);
        var url = tls == null ? runtime.InspectorBridgeUrl : $"wss://localhost:{port}";
        using var bridge = new GuaWebSocketContext(new GuaNetworkBridgeEndpoint(url, key, Pem("ca.pem")));
        using var owner = bridge.CreateGuardedDispatchSession();
        using var time = owner.AcquireGameTime(10000);
        var step = time.StepAsync(2, TimeSpan.FromSeconds(4));
        Assert.That(SpinWait.SpinUntil(() => runtime.GetGameTime().StepState == GuaStepState.Pending,
            TimeSpan.FromSeconds(2)), Is.True);
        Assert.That(runtime.PumpGameTime(), Is.EqualTo(2));
        Frame(runtime);
        var result = await step;
        Assert.That(result is { StepState: GuaStepState.Completed, AdvancedTicks: 2, Tick: 2,
            Paused: true, PublishedFrame: 2, GameTimeMicroseconds: 40000 }, Is.True);
        Assert.That(ticks, Is.EqualTo(new ulong[] { 1, 2 }));
        Assert.That(time.Release() is { Restored: true, Paused: true, Scale: .75 }, Is.True);
    }

    [TestCase(false)]
    [TestCase(true)]
    public async Task GameTimeUnavailableWithoutBindingOrDebugPermission(bool player)
    {
        using var runtime = new GuaRuntime();
        if (player)
        {
            runtime.BindGameTime(TimePolicy, _ => Assert.Fail(), true);
            runtime.SetObservationProfile(GuaObservationProfile.Player);
            Assert.That(runtime.HasGameTimeBinding, Is.False);
            Assert.Throws<UnauthorizedAccessException>(() => runtime.BindGameTime(TimePolicy, _ => Assert.Fail()));
        }
        Frame(runtime);
        using var bridge = Bridge(runtime);
        Assert.That(bridge.GetVersion().Capabilities, Does.Not.Contain("game_time_v1"));
        using var session = bridge.CreateGuardedDispatchSession();
        Assert.Throws<NotSupportedException>(() => session.AcquireGameTime(2000));
        var reply = await Wire(runtime.InspectorBridgeUrl,
            """{"id":1,"type":"game_time_acquire","expectedSessionEpoch":1,"leaseMs":2000}""");
        Assert.That(reply.GetProperty("ok").GetBoolean(), Is.False);
        Assert.That(reply.GetProperty("error").GetString(), Is.EqualTo(player ? "permission_denied" : "unsupported"));
        Assert.That(runtime.PumpGameTime(), Is.Zero);
    }

    [Test]
    public async Task GameTimeWireValidatesBeforeMutationAndBindsControlToItsConnection()
    {
        using var runtime = new GuaRuntime();
        runtime.BindGameTime(TimePolicy, _ => Assert.Fail(), true, .8);
        Frame(runtime);
        using var bridge = Bridge(runtime);
        using var socket = new ClientWebSocket();
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        await socket.ConnectAsync(new(runtime.InspectorBridgeUrl), timeout.Token);
        var nextId = 0;
        async Task<JsonElement> Exchange(string fields, string? error = null, bool malformed = false)
        {
            var message = "{\"id\":" + ++nextId + "," + fields + "}";
            await socket.SendAsync(Encoding.UTF8.GetBytes(message).AsMemory(), WebSocketMessageType.Text, true, timeout.Token);
            var reply = await ReadReply(socket, message, timeout.Token, malformed ? 0 : nextId);
            Assert.That(reply.GetProperty("ok").GetBoolean(), Is.EqualTo(error is null), message);
            if (error is null) return reply.GetProperty("result");
            Assert.That(reply.TryGetProperty("result", out _), Is.False);
            Assert.That(reply.GetProperty("error").GetString(), Is.EqualTo(error), message);
            return reply;
        }
        await Exchange("\"type\":\"game_time_acquire\",\"expectedSessionEpoch\":2,\"leaseMs\":6000", "stale_session");
        await Exchange("\"type\":\"game_time_acquire\",\"expectedSessionEpoch\":1,\"leaseMs\":10001", "invalid_request");
        Assert.That(runtime.GetGameTime().ControlId, Is.Zero);
        var acquired = await Exchange("\"type\":\"game_time_acquire\",\"expectedSessionEpoch\":1,\"leaseMs\":10000");
        var control = acquired.GetProperty("controlId").GetUInt64();
        Assert.That(control, Is.Positive);
        var before = runtime.GetGameTime();
        Assert.That(before.Controlled && !before.Owned && before.Paused, Is.True);
        var step = $"\"type\":\"game_time_step\",\"controlId\":{control},\"ticks\":";
        foreach (var ticks in new[] { "0", "-1", "11", "4294967297", "1.5", "1.00000000000000001", "false", "\"1\"", "null", "1e100" })
            await Exchange(step + ticks, "invalid_request");
        await Exchange(step + "1,\"ownerId\":2", "invalid_request");
        await Exchange(step + "1,\"profile\":\"debug\"", "invalid_request");
        await Exchange(step + "1,\"\\u0074icks\":2", "invalid_request", malformed: true);
        await Exchange("\"type\":\"game_time_step\",\"ticks\":1", "invalid_request");
        await Exchange($"\"type\":\"game_time_step\",\"controlId\":{control + 1},\"ticks\":1", "stale_session");
        using var other = bridge.CreateGuardedDispatchSession();
        Assert.That(Assert.Catch<InvalidOperationException>(() =>
            other.GameTime(GuaGameTimeCommand.Release, control))!.Message, Does.Contain("permission_denied"));
        Assert.That(runtime.GetGameTime(), Is.EqualTo(before));
        await Exchange($"\"type\":\"game_time_resume\",\"controlId\":{control}");
        var slow = $"\"type\":\"game_time_slow\",\"controlId\":{control},\"scale\":";
        foreach (var scale in new[] { "0", "-0.5", "1", "1.5", "0.1", "0.9", "1e999", "\"0.5\"" })
            await Exchange(slow + scale, "invalid_request");
        Assert.That(runtime.GetGameTime(), Is.EqualTo(before with { Paused = false }));
        Assert.That((await Exchange(slow + "0.25")).GetProperty("scale").GetDouble(), Is.EqualTo(.25));
        Assert.That((await Exchange(slow + "0.75")).GetProperty("scale").GetDouble(), Is.EqualTo(.75));
        await Exchange($"\"type\":\"game_time_normal\",\"controlId\":{control}");
        Assert.That(runtime.GetGameTime().Scale, Is.EqualTo(1d));
        await Exchange($"\"type\":\"game_time_release\",\"controlId\":{control}");
        Assert.That(runtime.GetGameTime() is { Restored: true, Paused: true, Scale: .8, Controlled: false }, Is.True);
    }

    [TestCase("stepId", "The game step was interrupted or replaced.")]
    [TestCase("tick", "Incorrect game step completion.")]
    [TestCase("advancedTicks", "Inconsistent game time response.")]
    [TestCase("publishedFrame", "Invalid game time response.")]
    public void GameTimeFaultyCompletionIsNeverReportedAsSuccess(string field, string expected)
    {
        using var runtime = new GuaRuntime();
        var applied = 0;
        runtime.BindGameTime(TimePolicy, _ => ++applied, true);
        Frame(runtime);
        using var bridge = Bridge(runtime);
        int injected = 0;
        using var proxy = new FaultProxy(runtime.InspectorBridgeUrl, (_, _) => false, (type, reply) =>
        {
            if (type == "game_time_step") { runtime.PumpGameTime(); Frame(runtime); }
            if (type != "get_game_time") return reply;
            var envelope = JsonNode.Parse(reply)!;
            var result = envelope["result"]!;
            if (result["stepState"]!.GetValue<string>() != "completed") return reply;
            result[field] = field switch { "publishedFrame" => 0, "advancedTicks" => 9, _ => 11 };
            if (field == "tick") result["gameTimeUs"] = 220000;
            Interlocked.Increment(ref injected);
            return envelope.ToJsonString();
        });
        using var remote = new GuaWebSocketContext(proxy.Url);
        using var session = remote.CreateGuardedDispatchSession();
        using var time = session.AcquireGameTime(10000);
        var exception = Assert.ThrowsAsync<InvalidDataException>(() => time.StepAsync(10, TimeSpan.FromSeconds(5)));
        Assert.That(injected, Is.EqualTo(1));
        Assert.That(applied, Is.EqualTo(10));
        Assert.That(exception!.Message, Is.EqualTo(expected));
        Assert.That(SpinWait.SpinUntil(() => runtime.GetGameTime() is { Restored: true, Controlled: false },
            TimeSpan.FromSeconds(3)), Is.True);
    }

    [Test]
    public void GameTimeCancelOrTimeoutRestoresBeforeAnyLatePump()
    {
        using var runtime = new GuaRuntime();
        runtime.BindGameTime(TimePolicy, _ => Assert.Fail(), true, .75);
        using var session = runtime.CreateGameInputSession();
        using (var time = session.AcquireGameTime(5000))
            Assert.ThrowsAsync<OperationCanceledException>(() =>
                time.StepAsync(10, TimeSpan.FromSeconds(1), new CancellationToken(true)));
        Assert.That(runtime.GetGameTime() is { Restored: true, StepState: GuaStepState.Idle }, Is.True);
        using (var time = session.AcquireGameTime(5000))
            Assert.ThrowsAsync<TimeoutException>(() => time.StepAsync(10, TimeSpan.FromMilliseconds(50)));
        Assert.That(runtime.PumpGameTime(), Is.Zero);
        Assert.That(runtime.GetGameTime() is { Restored: true, Paused: true, Scale: .75, Tick: 0,
            StepState: GuaStepState.Aborted, AdvancedTicks: 0 }, Is.True);
    }

    [TestCase("game_time_step", false)]
    [TestCase("game_time_step", true)]
    [TestCase("get_game_time", false)]
    [TestCase("get_game_time", true)]
    public async Task GameTimeInterruptedExchangeDoesNotWaitForReply(string blocked, bool cancel)
    {
        using var runtime = new GuaRuntime();
        runtime.BindGameTime(TimePolicy, _ => Assert.Fail("Unexpected late tick"), true, .75);
        Frame(runtime);
        using var bridge = Bridge(runtime);
        using var resume = new ManualResetEventSlim();
        var waiting = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var proxy = new FaultProxy(runtime.InspectorBridgeUrl, (_, _) => false, (type, reply) =>
        {
            if (type == blocked && runtime.GetGameTime().StepState == GuaStepState.Pending)
            {
                waiting.TrySetResult(true);
                resume.Wait(TimeSpan.FromSeconds(6));
            }
            return reply;
        });
        using var remote = new GuaWebSocketContext(proxy.Url, TimeSpan.FromSeconds(8));
        using var session = remote.CreateGuardedDispatchSession();
        using var time = session.AcquireGameTime(10000);
        using var cancellation = new CancellationTokenSource();
        var deadline = cancel ? TimeSpan.FromSeconds(8) : TimeSpan.FromMilliseconds(500);
        var task = Task.Run(() => time.StepAsync(10, deadline, cancellation.Token));
        try
        {
            await waiting.Task.WaitAsync(TimeSpan.FromSeconds(3));
            Assert.That(runtime.GetGameTime() is { Controlled: true, StepState: GuaStepState.Pending }, Is.True);
            if (cancel) cancellation.Cancel();
            Assert.That(await Task.WhenAny(task, Task.Delay(2000)), Is.SameAs(task),
                "StepAsync waited for the blocked WebSocket reply.");
            if (cancel) Assert.CatchAsync<OperationCanceledException>(async () => await task);
            else Assert.ThrowsAsync<TimeoutException>(async () => await task);
            Assert.Throws<ObjectDisposedException>(() => session.GameTime());
        }
        finally { resume.Set(); } // Let the proxy relay the peer disconnect.
        Assert.That(SpinWait.SpinUntil(() => runtime.GetGameTime() is { Controlled: false, Restored: true,
            Paused: true, Scale: .75, StepState: GuaStepState.Aborted, LastEnd: GuaGameTimeEnd.Disconnected,
            Tick: 0, AdvancedTicks: 0 }, TimeSpan.FromSeconds(3)), Is.True);
        Assert.That(runtime.PumpGameTime(), Is.Zero);
    }

    [TestCase("sessionEpoch", 2)]
    [TestCase("maxStepTicks", 11)]
    public void GameTimeMismatchedReceiptClosesOwnerBeforeLatePump(string field, int value)
    {
        using var runtime = new GuaRuntime();
        runtime.BindGameTime(TimePolicy, _ => Assert.Fail("Unexpected late tick"), true);
        Frame(runtime);
        using var bridge = Bridge(runtime);
        int injected = 0;
        using var proxy = new FaultProxy(runtime.InspectorBridgeUrl, (_, _) => false, (type, reply) =>
        {
            if (type != "game_time_step") return reply;
            var envelope = JsonNode.Parse(reply)!;
            envelope["result"]![field] = value;
            Interlocked.Increment(ref injected);
            return envelope.ToJsonString();
        });
        using var remote = new GuaWebSocketContext(proxy.Url);
        using var session = remote.CreateGuardedDispatchSession();
        using var time = session.AcquireGameTime(10000);
        var error = Assert.CatchAsync<Exception>(() => time.StepAsync(10, TimeSpan.FromSeconds(3)));
        Assert.That(injected, Is.EqualTo(1));
        Assert.That(SpinWait.SpinUntil(() => runtime.GetGameTime() is { Controlled: false, Restored: true,
            LastEnd: GuaGameTimeEnd.Disconnected, StepState: GuaStepState.Aborted, AdvancedTicks: 0 },
            TimeSpan.FromSeconds(2)), Is.True, "Uncorrelated receipt left the step executable.");
        Assert.That(error, Is.TypeOf<InvalidDataException>());
        Assert.That(error!.Message, Is.EqualTo("Game time response does not match the acquisition."));
        Assert.Throws<ObjectDisposedException>(() => session.GameTime());
        Assert.That(runtime.PumpGameTime(), Is.Zero);
    }

    [Test]
    public void GameTimeLostReceiptPreservesTransportFailureAndAbortsTheAcceptedStep()
    {
        using var runtime = new GuaRuntime();
        runtime.BindGameTime(TimePolicy, _ => Assert.Fail("Unexpected late tick"), true);
        Frame(runtime);
        using var bridge = Bridge(runtime);
        using var proxy = new FaultProxy(runtime.InspectorBridgeUrl, (type, _) =>
            type == "game_time_step" && runtime.GetGameTime().StepState == GuaStepState.Pending);
        using var remote = new GuaWebSocketContext(proxy.Url);
        using var session = remote.CreateGuardedDispatchSession();
        var error = Assert.CatchAsync<Exception>(async () =>
        {
            using var time = session.AcquireGameTime(10000);
            await time.StepAsync(10, TimeSpan.FromSeconds(3));
        });
        Assert.That(proxy.Dropped, Is.EqualTo(1));
        Assert.That(SpinWait.SpinUntil(() => runtime.GetGameTime() is { Controlled: false, Restored: true,
            LastEnd: GuaGameTimeEnd.Disconnected, StepState: GuaStepState.Aborted, AdvancedTicks: 0 },
            TimeSpan.FromSeconds(2)), Is.True);
        Assert.That(runtime.PumpGameTime(), Is.Zero);
        Assert.That(error, Is.InstanceOf<WebSocketException>());
    }
}
