using Gua.Runtime;
using Gua.Core;
using System.Text.Json;

using var runtime = new GuaRuntime();
using var build = JsonDocument.Parse(runtime.GetBuildInfoJson());
#if GUA_REMOTE_AUTOMATION
if (!build.RootElement.GetProperty("remoteEnabled").GetBoolean()) throw new Exception("Wrong selected prebuilt mode.");
#else
if (build.RootElement.GetProperty("remoteEnabled").GetBoolean()) throw new Exception("OFF game loaded a remote-capable DLL.");
#endif
runtime.BeginFrame("game");
runtime.RegisterNode(new("local", "button", "Local APIs remain available", new(0, 0, 10, 10)));
runtime.EndFrame();
if (!runtime.GetUiTreeJson().Contains("Local APIs remain available")) throw new Exception("Local API regression.");
#if GUA_REMOTE_AUTOMATION
if (!runtime.StartInspectorBridge(19467)) throw new Exception("Explicit remote mode failed.");
#if GUA_PLAYER_ONLY
try { runtime.SetObservationProfile(GuaObservationProfile.Debug); throw new Exception("Player ceiling escaped."); }
catch (InvalidOperationException) { }
#endif
runtime.StopInspectorBridge();
string networkKey = Convert.ToHexString(System.Security.Cryptography.RandomNumberGenerator.GetBytes(32)).ToLowerInvariant();
bool networkStarted = runtime.StartNetworkInspectorBridge(System.Net.IPAddress.Loopback, networkKey, 19467);
#if GUA_PLAYER_ONLY
if (networkStarted || runtime.InspectorBridgeRunning) throw new Exception("Player opened a Network listener.");
#else
if (!networkStarted) throw new Exception("Testing game rejected explicit Network configuration.");
using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
using var client = new System.Net.WebSockets.ClientWebSocket();
await client.ConnectAsync(new Uri(runtime.InspectorBridgeUrl), timeout.Token);
await client.SendAsync(System.Text.Encoding.ASCII.GetBytes(networkKey).AsMemory(), System.Net.WebSockets.WebSocketMessageType.Text, true, timeout.Token);
using var message = new MemoryStream();
var buffer = new byte[128];
System.Net.WebSockets.ValueWebSocketReceiveResult frame;
do {
    frame = await client.ReceiveAsync(buffer.AsMemory(), timeout.Token);
    if (frame.MessageType != System.Net.WebSockets.WebSocketMessageType.Text || message.Length + frame.Count > 128)
        throw new Exception("Expected authentication acknowledgement before game data.");
    message.Write(buffer, 0, frame.Count);
} while (!frame.EndOfMessage);
using var ack = JsonDocument.Parse(message.ToArray());
if (ack.RootElement.GetProperty("type").GetString() != "authenticated") throw new Exception("Network authentication failed.");
client.Abort();
runtime.StopInspectorBridge();
#endif
#else
if (runtime.InspectorBridgeRunning) throw new Exception("OFF game started a listener.");
#endif
Console.WriteLine("game-owned policy: " + GuaGameNativePolicy.RemoteMode);
