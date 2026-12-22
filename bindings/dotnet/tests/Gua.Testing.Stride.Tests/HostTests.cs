using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using NUnit.Framework;

namespace Gua.Testing.Stride.Tests;

[TestFixture, NonParallelizable]
public sealed class HostTests
{
    private static string Fixture => Environment.GetEnvironmentVariable("GUA_STRIDE_FIXTURE")
        ?? throw new InvalidOperationException("Run scripts/test-stride-package.ps1 to build the process fixture.");
    private DirectoryInfo work = null!;

    [SetUp]
    public void SetUp() => work = Directory.CreateTempSubdirectory("gua stride ");

    [TearDown]
    public void TearDown() => work.Delete(recursive: true);

    [Test]
    public async Task ParallelLaunchBindsEachProcessAndPreservesArgumentBoundaries()
    {
        const string argument = "two words \"quoted\" \\";
        var port = AvailablePort();
        var first = StrideGameTestHost.LaunchAsync(Fixture, new()
        {
            Arguments = ["ready", argument], WorkingDirectory = work.FullName, BridgePort = port,
            EnvironmentVariables = new Dictionary<string, string> { ["GUA_BRIDGE_PORT"] = "0" },
        });
        var second = StrideGameTestHost.LaunchAsync(Fixture, new()
        {
            Arguments = ["ready", "second"], WorkingDirectory = work.CreateSubdirectory("second").FullName,
        });
        try
        {
            var games = await Task.WhenAll(first, second);
            Assert.That(games, Has.Length.EqualTo(2));
            Assert.That(games[0].ProcessId, Is.Not.EqualTo(games[1].ProcessId));
            Assert.That(games[0].BridgePort, Is.EqualTo(port));
            Assert.That(games[1].BridgePort, Is.Not.EqualTo(port));
            foreach (var game in games)
            {
                Assert.That(game.ProcessId, Is.Positive);
                GuaAssertions.GetById(game.Context, "pid").ToHaveLabel(game.ProcessId.ToString()!);
            }
            GuaAssertions.GetById(games[0].Context, "argument").ToHaveLabel(argument);
            GuaAssertions.GetById(games[1].Context, "argument").ToHaveLabel("second");
            Assert.That(File.ReadAllText(Path.Combine(work.FullName, "ready")), Is.EqualTo(games[0].ProcessId.ToString()));
        }
        finally
        {
            if (first.IsCompletedSuccessfully) first.Result.Dispose();
            if (second.IsCompletedSuccessfully) second.Result.Dispose();
        }
        AssertClosed(first.Result);
        AssertClosed(second.Result);
    }

    [Test]
    public async Task SameAdapterAtRequestedPortCannotStandInForTheLaunchedGame()
    {
        await using var other = await StrideGameTestHost.LaunchAsync(Fixture, Options("ready"));
        var error = Assert.ThrowsAsync<InvalidDataException>(async () =>
        {
            await using var wrong = await StrideGameTestHost.LaunchAsync(Fixture, new()
            {
                BridgePort = other.BridgePort, Arguments = ["idle"], WorkingDirectory = work.FullName,
                ExpectedScreen = "fixture",
            });
        });
        Assert.That(error!.Message, Does.Contain("authenticate"));
        GuaAssertions.GetById(other.Context, "pid").ToHaveLabel(other.ProcessId.ToString()!);
    }

    [Test]
    public void MissingFileAndEarlyExitAreDistinctAndDoNotReportChildOutput()
    {
        Assert.ThrowsAsync<FileNotFoundException>(async () =>
            await StrideGameTestHost.LaunchAsync(Path.Combine(work.FullName, "missing.exe")));
        var error = Assert.ThrowsAsync<StrideGameExitedException>(async () =>
            await StrideGameTestHost.LaunchAsync(Fixture, new()
            {
                WorkingDirectory = work.FullName, Arguments = ["exit", "private-argument"],
                EnvironmentVariables = new Dictionary<string, string> { ["FIXTURE_SECRET"] = "private-environment" },
            }));
        Assert.That(error!.ExitCode, Is.EqualTo(42));
        Assert.That(error.ToString(), Does.Not.Contain("private-argument").And.Not.Contain("private-environment"));
    }

    [TestCase("unpublished", null)]
    [TestCase("ready", "different-screen")]
    [TestCase("stall", null)]
    public void StartupDeadlineClosesTheChildBeforeReturning(string mode, string? screen)
    {
        var clock = Stopwatch.StartNew();
        var error = Assert.ThrowsAsync<TimeoutException>(async () =>
        {
            await using var game = await StrideGameTestHost.LaunchAsync(Fixture, new()
            {
                Arguments = [mode], WorkingDirectory = work.FullName, ExpectedScreen = screen,
                ConnectTimeout = TimeSpan.FromSeconds(4), RequestTimeout = TimeSpan.FromSeconds(30),
            });
        });
        Assert.That(error!.Message, Does.Contain("first Stride UI frame"));
        Assert.That(clock.Elapsed, Is.LessThan(TimeSpan.FromSeconds(12)));
        var marker = mode == "stall" ? "connected" : "ready";
        AssertExited(int.Parse(File.ReadAllText(Path.Combine(work.FullName, marker))));
    }

    [Test]
    public async Task CancellationInterruptsAnUnresponsiveHandshakeAndReapsTheChild()
    {
        using var cancellation = new CancellationTokenSource();
        var launch = StrideGameTestHost.LaunchAsync(Fixture, Options("stall"), cancellation.Token);
        var marker = Path.Combine(work.FullName, "connected");
        try
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            while (!File.Exists(marker) || new FileInfo(marker).Length == 0)
                await Task.Delay(10, deadline.Token);
        }
        finally { cancellation.Cancel(); }
        var error = Assert.CatchAsync<OperationCanceledException>(async () =>
            await launch.WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.That(error!.CancellationToken, Is.EqualTo(cancellation.Token));
        AssertExited(int.Parse(File.ReadAllText(marker)));
    }

    [Test]
    public void FailedTestBodyDisposesTheConnectionAndOwnedGame()
    {
        StrideGameTestHost? host = null;
        var error = Assert.ThrowsAsync<AssertionException>(async () =>
        {
            await using var game = await StrideGameTestHost.LaunchAsync(Fixture, Options("ready"));
            host = game;
            throw new AssertionException("test failure");
        });
        Assert.That(error!.Message, Is.EqualTo("test failure"));
        AssertClosed(host!);
    }

    [Test]
    public void CancelledLocatorWaitDisposesTheConnectionAndOwnedGame()
    {
        StrideGameTestHost? host = null;
        using var cancellation = new CancellationTokenSource();
        var error = Assert.CatchAsync<OperationCanceledException>(async () =>
        {
            await using var game = await StrideGameTestHost.LaunchAsync(Fixture, Options("ready"));
            host = game;
            var waiting = GuaAssertions.Query(game.Context).ById("missing")
                .ResolveAsync(timeout: TimeSpan.FromSeconds(10), cancellationToken: cancellation.Token);
            cancellation.Cancel();
            await waiting;
        });
        Assert.That(error!.CancellationToken, Is.EqualTo(cancellation.Token));
        AssertClosed(host!);
    }

    [TestCase(false)]
    [TestCase(true)]
    public async Task AttachOnlyClosesItsConnection(bool authenticated)
    {
        int port = AvailablePort();
        var key = authenticated ? Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32)) : null;
        using var external = StartExternal(port, key);
        try
        {
            Task<StrideGameTestHost> Attach() => key == null
                ? StrideGameTestHost.ConnectAsync(port)
                : StrideGameTestHost.ConnectAsync(new GuaNetworkBridgeEndpoint($"ws://127.0.0.1:{port}", key));
            await using var host = await Attach();
            Assert.That(host.ProcessId, Is.Null);
            GuaAssertions.GetById(host.Context, "pid").ToHaveLabel(external.Id.ToString());
            host.Dispose();
            Assert.Throws<ObjectDisposedException>(() => host.RemoteContext.GetUiTreeJson());
            Assert.That(external.HasExited, Is.False);
            await using var again = await Attach();
            GuaAssertions.GetById(again.Context, "pid").ToHaveLabel(external.Id.ToString());
        }
        finally { StopExternal(external); }
    }

    [Test]
    public async Task DisconnectedHostCannotRebindToAReplacementOnTheSamePort()
    {
        int port = AvailablePort();
        using var original = StartExternal(port);
        StrideGameTestHost host;
        try { host = await StrideGameTestHost.ConnectAsync(port); }
        finally { StopExternal(original); }
        using var bound = host;
        using var replacement = StartExternal(port);
        try
        {
            await using var fresh = await StrideGameTestHost.ConnectAsync(port);
            GuaAssertions.GetById(fresh.Context, "pid").ToHaveLabel(replacement.Id.ToString());
            // A locator aborts its socket after an interrupted exchange. A bare
            // WebSocket send failure alone need not transition it out of Open.
            Assert.That(() => GuaAssertions.Query(bound.Context).ById("pid").Resolve(),
                Throws.InstanceOf<WebSocketException>().Or.InstanceOf<InvalidOperationException>());
            Assert.That(() => bound.RemoteContext.GetUiTreeJson(),
                Throws.InvalidOperationException.With.Message.Contains("no longer active"));
        }
        finally { StopExternal(replacement); }
    }

    [Test]
    public void RejectsAnotherAdapterAndReapsTheProcess()
    {
        Assert.ThrowsAsync<InvalidDataException>(async () =>
        {
            await using var game = await StrideGameTestHost.LaunchAsync(Fixture, Options("other"));
        });
        AssertExited(int.Parse(File.ReadAllText(Path.Combine(work.FullName, "ready"))));
    }

    private StrideLaunchOptions Options(string mode) => new() { Arguments = [mode], WorkingDirectory = work.FullName };

    private static int AvailablePort()
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        return ((IPEndPoint)listener.LocalEndpoint).Port;
    }

    private Process StartExternal(int port, string? key = null)
    {
        var info = new ProcessStartInfo(Fixture, "ready") { WorkingDirectory = work.FullName, UseShellExecute = false };
        info.Environment["GUA_BRIDGE_PORT"] = port.ToString();
        info.Environment["GUA_STRIDE_LAUNCH_KEY"] = key;
        return Process.Start(info)!;
    }

    private static void StopExternal(Process game)
    {
        if (!game.HasExited) game.Kill();
        Assert.That(game.WaitForExit(5000), Is.True);
    }

    private static void AssertClosed(StrideGameTestHost host)
    {
        Assert.Throws<ObjectDisposedException>(() => host.RemoteContext.GetUiTreeJson());
        AssertExited(host.ProcessId!.Value);
    }

    private static void AssertExited(int pid)
    {
        try
        {
            using var process = Process.GetProcessById(pid);
            Assert.That(process.HasExited, Is.True, $"Fixture {pid} survived teardown.");
        }
        catch (ArgumentException) { /* Already reaped. */ }
    }
}
