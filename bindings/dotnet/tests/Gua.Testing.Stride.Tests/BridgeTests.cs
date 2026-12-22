using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using NUnit.Framework;

namespace Gua.Testing.Stride.Tests;

// A controlled WebSocket peer exercises replies that a healthy game never sends.
[TestFixture, NonParallelizable]
public sealed class BridgeTests
{
    private readonly byte[] buffer = new byte[1024];
    private HttpListener listener = null!;
    private CancellationTokenSource deadline = null!;
    private string key = null!;
    private WebSocket peer = null!;
    private Task<StrideGameTestHost> connecting = null!;

    [SetUp]
    public async Task Connect()
    {
        int port;
        using (var socket = new TcpListener(IPAddress.Loopback, 0))
        {
            socket.Start();
            port = ((IPEndPoint)socket.LocalEndpoint).Port;
        }
        listener = new HttpListener();
        listener.Prefixes.Add($"http://127.0.0.1:{port}/");
        listener.Start();
        deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        key = Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32));
        var endpoint = new GuaNetworkBridgeEndpoint($"ws://127.0.0.1:{port}", key);
        connecting = StrideGameTestHost.ConnectAsync(endpoint,
            new() { ConnectTimeout = TimeSpan.FromSeconds(9), RequestTimeout = TimeSpan.FromSeconds(2) },
            deadline.Token);
        var request = await listener.GetContextAsync().WaitAsync(deadline.Token);
        peer = (await request.AcceptWebSocketAsync(null)).WebSocket;
        var auth = await peer.ReceiveAsync(buffer.AsMemory(), deadline.Token);
        Assert.That(Encoding.ASCII.GetString(buffer, 0, auth.Count) == key, Is.True);
        await Send(new { type = "authenticated" });
    }

    [TearDown]
    public void Close()
    {
        deadline.Cancel();
        if (connecting.IsCompletedSuccessfully) connecting.Result.Dispose();
        peer.Dispose();
        listener.Close();
        deadline.Dispose();
    }

    [Test]
    public async Task StartupRejectsAnErrorWithoutEchoingTheKey()
    {
        await Reject("get_version");
        var error = Assert.ThrowsAsync<InvalidDataException>(async () => await connecting);
        AssertSafe(error!);
        await AssertDisconnected();
    }

    [TestCase("raw", "get_ui_tree")]
    [TestCase("typed", "get_context_status")]
    [TestCase("locator", "get_ui_tree")]
    public async Task RejectedCommandsPreserveTheReasonWithoutEchoingTheKey(string api, string command)
    {
        await SendVersion();
        await SendTree(await ReceiveId("get_ui_tree"), []);
        await using var game = await connecting;
        var operation = Task.Run(() =>
        {
            switch (api)
            {
                case "raw": game.RemoteContext.GetUiTreeJson(); break;
                case "typed": game.RemoteContext.GetContextStatus(); break;
                case "locator": GuaAssertions.Query(game.Context).ById("missing").Resolve(); break;
            }
        });
        await Reject(command);
        var error = Assert.CatchAsync<InvalidOperationException>(async () => await operation);
        AssertSafe(error!);
        Assert.That(error!.Message, Does.Contain("rejected"));
    }

    [TestCase("null-node")]
    [TestCase("missing-fields")]
    [TestCase("wrong-id")]
    public async Task InvalidFirstObservationCannotCompleteStartup(string fault)
    {
        await SendVersion();
        var id = await ReceiveId("get_ui_tree");
        object?[] nodes = fault switch
        {
            "null-node" => [null],
            "missing-fields" => [new { id = "broken" }],
            _ => [],
        };
        await SendTree(fault == "wrong-id" ? id + 1 : id, nodes);
        Assert.ThrowsAsync<InvalidDataException>(async () => await connecting);
        await AssertDisconnected();
    }

    [Test]
    public async Task PushNotificationsCannotExtendTheRequestDeadline()
    {
        await ReceiveId("get_version");
        var clock = Stopwatch.StartNew();
        int pushes = 0;
        while (!connecting.IsCompleted && clock.Elapsed < TimeSpan.FromSeconds(5))
        {
            try { await Send(new { type = "snapshot" }); }
            catch (WebSocketException) { break; }
            pushes++;
            await Task.WhenAny(connecting, Task.Delay(100, deadline.Token));
        }
        Assert.That(pushes, Is.GreaterThan(1));
        Assert.That(connecting.IsCompleted, Is.True, "Pushes extended a two-second request past five seconds.");
        Assert.ThrowsAsync<TimeoutException>(async () => await connecting);
        await AssertDisconnected();
    }

    private void AssertSafe(Exception error)
    {
        Assert.That(error.ToString().Contains(key, StringComparison.Ordinal), Is.False);
        Assert.That(error.InnerException, Is.Null);
    }

    private async Task SendVersion() => await Send(new
    {
        id = await ReceiveId("get_version"), ok = true,
        result = new
        {
            protocolSchemaVersion = "1", coreVersion = "test", runtimeVersion = "test",
            godotPluginVersion = (string?)null, abiVersion = 1, buildId = "test",
            capabilities = Array.Empty<string>(), adapterVersions = new { stride = "test" },
        },
    });

    private Task SendTree(int id, object?[] nodes) => Send(new
    {
        id, ok = true, result = new { schemaVersion = 2, sessionEpoch = 1, frameSequence = 1, revision = 1, screen = "counter", nodes },
    });

    private async Task Reject(string command) =>
        await Send(new { id = await ReceiveId(command), ok = false, error = $"rejected {key}" });

    private async Task Send(object value) => await peer.SendAsync(JsonSerializer.SerializeToUtf8Bytes(value),
        WebSocketMessageType.Text, true, deadline.Token);

    private async Task<int> ReceiveId(string expected)
    {
        var message = await peer.ReceiveAsync(buffer.AsMemory(), deadline.Token);
        Assert.That(message.EndOfMessage, Is.True);
        using var command = JsonDocument.Parse(buffer.AsMemory(0, message.Count));
        Assert.That(command.RootElement.GetProperty("type").GetString(), Is.EqualTo(expected));
        return command.RootElement.GetProperty("id").GetInt32();
    }

    private async Task AssertDisconnected()
    {
        try
        {
            var end = await peer.ReceiveAsync(buffer.AsMemory(), deadline.Token);
            Assert.That(end.MessageType, Is.EqualTo(WebSocketMessageType.Close));
        }
        catch (WebSocketException) { /* Disposing a failed connection may abort the socket. */ }
    }
}
