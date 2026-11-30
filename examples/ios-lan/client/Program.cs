using System.Diagnostics;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using Gua.Core;
using Gua.Testing;

bool network = args is ["network"];
if (!network && args is not ["loopback"]) throw new ArgumentException("Select loopback or network.");
var url = network ? Environment.GetEnvironmentVariable("GUA_BRIDGE_URL") ?? throw new ArgumentException("Set GUA_BRIDGE_URL.")
    : "ws://127.0.0.1:8765";
var key = network ? Environment.GetEnvironmentVariable("GUA_BRIDGE_KEY") ?? throw new ArgumentException("Set GUA_BRIDGE_KEY.") : null;
var ca = Environment.GetEnvironmentVariable("GUA_BRIDGE_CA_FILE");
GuaWebSocketContext Connect(string? credential) => credential == null
    ? new GuaWebSocketContext(url) : new GuaWebSocketContext(new GuaNetworkBridgeEndpoint(url, credential, ca));

int ReadScore(GuaWebSocketContext context)
{
    var tree = context.GetRemoteTree();
    if (tree.Screen != "ios-lan") throw new InvalidDataException("Unexpected screen.");
    var button = tree.Nodes.Single(n => n.Id == "play" && n.Role == "button" && n.Visible && n.Enabled);
    var match = Regex.Match(button.Label, @"^Play \(([0-9]+)\)$");
    if (!match.Success) throw new InvalidDataException("Missing game score.");
    return int.Parse(match.Groups[1].Value);
}

int initial;
using (var first = Connect(key)) {
    first.WaitUntilAvailable(TimeSpan.FromSeconds(20));
    initial = ReadScore(first);
}
if (network) {
    using var rejected = Connect(Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32)));
    try {
        rejected.EnqueueClick("play");
        throw new InvalidOperationException("An incorrect key permitted the click.");
    } catch (InvalidDataException) { /* Authentication acknowledgement refused. */ }
      catch (WebSocketException) { /* The native host closed the unauthenticated socket. */ }
}

using (var client = Connect(key)) {
    if (ReadScore(client) != initial) throw new InvalidDataException("Score changed before the authorized click.");
    var focus = Perform(client, GuaActionType.Focus);
    if (focus.Succeeded || focus.Error != GuaActionError.Unsupported)
        throw new InvalidDataException("Touch-only sample did not report unsupported focus.");
    var click = Perform(client, GuaActionType.Click);
    if (!click.Succeeded || click.Error != GuaActionError.None) throw new InvalidDataException("Click failed.");
}
using var reconnected = Connect(key);
if (ReadScore(reconnected) != initial + 1) throw new InvalidDataException("Reconnected client did not observe exactly one point.");
Console.WriteLine($"Gua iOS {args[0]} passed: score {initial} -> {initial + 1}, click completed, fresh connection verified.");

static GuaActionEvent Perform(GuaWebSocketContext client, GuaActionType type)
{
    if (client.EnqueueAction(new(type, "play"), out var id) != GuaActionError.None || id == 0)
        throw new InvalidOperationException($"{type} was not accepted.");
    var timer = Stopwatch.StartNew();
    GuaActionEvent action;
    while (!client.TryPollActionEvent(id, out action)) {
        if (timer.Elapsed > TimeSpan.FromSeconds(10)) throw new TimeoutException($"{type} completion timed out.");
        Thread.Sleep(20);
    }
    if (action.RequestId != id || action.Action != type || action.NodeId != "play")
        throw new InvalidDataException($"Incorrect {type} completion.");
    return action;
}
