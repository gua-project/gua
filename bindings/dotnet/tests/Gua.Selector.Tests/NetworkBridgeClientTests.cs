using System.Net;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using Gua.Core;
using Gua.Runtime;
using Gua.Testing;
using Gua.Testing.Godot;
using NUnit.Framework;

namespace Gua.Selector.Tests;

[TestFixture, NonParallelizable]
public sealed class NetworkBridgeClientTests
{
    private static string NewKey() => Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32));

    private static int ReservePort()
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        return ((IPEndPoint)listener.LocalEndpoint).Port;
    }

    private static IGuaContext Client(bool godot, GuaNetworkBridgeEndpoint endpoint) =>
        godot ? new GuaRemoteContext(endpoint, TimeSpan.FromSeconds(5)) : new GuaWebSocketContext(endpoint);

    [Test]
    public void VerifiedWssRequiresTrustedIssuerAndMatchingHost()
    {
        var directory = Environment.GetEnvironmentVariable("GUA_TEST_TLS_FIXTURE_DIR");
        if (directory == null) Assert.Ignore("Requires TLS-enabled native runtime and localhost PEM fixture (ca.pem, leaf.pem, leaf.key).");
        using var runtime = new GuaRuntime();
        string key = NewKey();
        int port = ReservePort();
        string ca = Path.Combine(directory!, "ca.pem");
        Assert.That(runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, port,
            Path.Combine(directory!, "leaf.pem"), Path.Combine(directory!, "leaf.key")), Is.True);
        using var unknownIssuer = new GuaWebSocketContext(new GuaNetworkBridgeEndpoint($"wss://localhost:{port}", key));
        Assert.Throws<WebSocketException>(() => unknownIssuer.GetUiTreeJson());
        using var wrongName = new GuaWebSocketContext(new GuaNetworkBridgeEndpoint($"wss://127.0.0.1:{port}", key, ca));
        Assert.Throws<WebSocketException>(() => wrongName.GetUiTreeJson());
        using var verified = new GuaWebSocketContext(new GuaNetworkBridgeEndpoint($"wss://localhost:{port}", key, ca));
        Assert.That(verified.GetVersion(), Is.Not.Null);
    }

    [TestCase(false)]
    [TestCase(true)]
    public void NetworkKeyGatesObservationAndActions(bool godot)
    {
        using var runtime = new GuaRuntime();
        runtime.BeginFrame("test");
        runtime.RegisterNode(new GuaNodeDescriptor("play", "button", "Play", new GuaBounds(1, 1, 32, 20)));
        runtime.EndFrame();
        string key = NewKey();
        Assert.That(runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, ReservePort()), Is.True);
        var rejected = Client(godot, new(runtime.InspectorBridgeUrl, NewKey()));
        using ((IDisposable)rejected) {
            var error = Assert.Catch(() => rejected.EnqueueClick("play"));
            Assert.That(error, Is.InstanceOf<InvalidDataException>().Or.InstanceOf<WebSocketException>());
            Assert.That(runtime.TryConsumeAction(GuaActionType.Click, "play", out _), Is.False);
        }
        var client = Client(godot, new(runtime.InspectorBridgeUrl, key));
        using ((IDisposable)client) {
            Assert.That(client.GetUiTreeJson(), Does.Contain("play"));
            Assert.That(client.EnqueueClick("play"), Is.True);
            Assert.That(runtime.TryConsumeAction(GuaActionType.Click, "play", out _), Is.True);
        }
    }

    [TestCase(false)]
    [TestCase(true)]
    public async Task FailedAcknowledgementRequiresFreshAuthentication(bool godot)
    {
        int port = ReservePort();
        using var listener = new HttpListener();
        listener.Prefixes.Add($"http://127.0.0.1:{port}/");
        listener.Start();
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        string key = NewKey();
        var finished = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        async Task Serve()
        {
            foreach (bool valid in new[] { false, true }) {
                var request = await listener.GetContextAsync().WaitAsync(timeout.Token);
                using var peer = (await request.AcceptWebSocketAsync(null)).WebSocket;
                var bytes = new byte[1024];
                var first = await peer.ReceiveAsync(bytes.AsMemory(), timeout.Token);
                Assert.That(Encoding.ASCII.GetString(bytes, 0, first.Count) == key, Is.True);
                string ack = valid ? """{"type":"authenticated"}""" : """{"type":null}""";
                await peer.SendAsync(Encoding.UTF8.GetBytes(ack).AsMemory(), WebSocketMessageType.Text, true, timeout.Token);
                if (!valid) {
                    try {
                        var end = await peer.ReceiveAsync(bytes.AsMemory(), timeout.Token);
                        Assert.That(end.MessageType, Is.EqualTo(WebSocketMessageType.Close));
                    } catch (WebSocketException) { /* The failed handshake aborts this socket. */ }
                    continue;
                }
                var received = await peer.ReceiveAsync(bytes.AsMemory(), timeout.Token);
                using var command = System.Text.Json.JsonDocument.Parse(bytes.AsMemory(0, received.Count));
                Assert.That(command.RootElement.GetProperty("type").GetString(), Is.EqualTo("get_ui_tree"));
                var id = command.RootElement.GetProperty("id").GetInt32();
                string reply = $$$"""{"id":{{{id}}},"ok":true,"result":{"title":"ready"}}""";
                await peer.SendAsync(Encoding.UTF8.GetBytes(reply).AsMemory(), WebSocketMessageType.Text, true, timeout.Token);
                await finished.Task.WaitAsync(timeout.Token);
            }
        }
        var server = Task.Run(Serve);
        var client = Client(godot, new($"ws://127.0.0.1:{port}", key));
        try {
            using var owned = (IDisposable)client;
            Assert.ThrowsAsync<InvalidDataException>(async () => await ((IGuaAsyncClockContext)client).PauseClockAsync());
            Assert.That(client.GetUiTreeJson(), Does.Contain("ready"));
        } finally {
            finished.TrySetResult();
            await server;
        }
    }
}
