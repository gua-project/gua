using System.Net;
using System.Net.Sockets;
using Gua.Core;
using Gua.Runtime;

// Headless process fixture. Only the separate desktop test exercises Stride.
var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT")!);
var key = Environment.GetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY");
var mode = args[0];
var pid = Environment.ProcessId.ToString();
if (mode == "exit")
{
    Console.WriteLine(args[1]);
    Console.Error.WriteLine(Environment.GetEnvironmentVariable("FIXTURE_SECRET"));
    return 42;
}
if (mode == "stall")
{
    using var listener = new TcpListener(IPAddress.Loopback, port);
    listener.Start();
    using var client = await listener.AcceptTcpClientAsync();
    File.WriteAllText("connected", pid);
    await Task.Delay(Timeout.Infinite);
}
if (mode == "idle") await Task.Delay(Timeout.Infinite);

using var runtime = new GuaRuntime();
runtime.SetAdapterVersion(mode == "other" ? "unity" : "stride", "fixture");
// Publish the process marker before it can be observed or rejected remotely.
File.WriteAllText("ready", pid);
if (!(key == null ? runtime.StartInspectorBridge(port) : runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, port)))
    return 43;

if (mode != "unpublished")
{
    runtime.BeginFrame("fixture");
    runtime.RegisterNode(new GuaNodeDescriptor("pid", "text", pid, new GuaBounds(0, 0, 80, 30)));
    if (args.Length > 1)
        runtime.RegisterNode(new GuaNodeDescriptor("argument", "text", args[1], new GuaBounds(0, 30, 80, 30)));
    runtime.EndFrame();
}
await Task.Delay(Timeout.Infinite);
return 0;
