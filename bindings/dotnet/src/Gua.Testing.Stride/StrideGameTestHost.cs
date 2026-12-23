using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using Gua.Core;

namespace Gua.Testing.Stride;

public sealed class StrideGameExitedException(int exitCode)
    : InvalidOperationException($"The Stride game exited before its first observation (exit code {exitCode}).")
{
    public int ExitCode { get; } = exitCode;
}

/// <summary>Owns one bridge connection and, only for LaunchAsync, the game process.</summary>
public sealed class StrideGameTestHost : IDisposable, IAsyncDisposable
{
    private readonly Process? process;
    private int disposed;

    private StrideGameTestHost(GuaWebSocketContext context, Process? process, int port)
    {
        RemoteContext = context;
        this.process = process;
        ProcessId = process?.Id;
        BridgePort = port;
    }

    public IGuaContext Context => RemoteContext;
    public GuaWebSocketContext RemoteContext { get; }
    public int? ProcessId { get; }
    public int BridgePort { get; }

    public static Task<StrideGameTestHost> LaunchAsync(string executablePath, StrideLaunchOptions? options = null,
        CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        options ??= new();
        ArgumentException.ThrowIfNullOrWhiteSpace(executablePath);
        if (options.BridgePort is < 1 or > 65535) throw new ArgumentOutOfRangeException(nameof(options.BridgePort));
        var executable = Path.GetFullPath(executablePath);
        if (!File.Exists(executable)) throw new FileNotFoundException("Stride game executable not found.", executable);
        var directory = Path.GetFullPath(options.WorkingDirectory ?? Path.GetDirectoryName(executable)!);
        if (!Directory.Exists(directory)) throw new DirectoryNotFoundException("Stride game working directory not found.");

        var info = new ProcessStartInfo(executable)
        {
            WorkingDirectory = directory,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };
        foreach (var argument in options.Arguments) info.ArgumentList.Add(argument);
        foreach (var (name, value) in options.EnvironmentVariables) info.Environment[name] = value;

        // Port selection is only a convenience. A different game could bind it
        // before this child does, so never fall back to an unauthenticated socket.
        var port = options.BridgePort ?? AvailablePort();
        var key = Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(32));
        info.Environment["GUA_BRIDGE_PORT"] = port.ToString(CultureInfo.InvariantCulture);
        info.Environment["GUA_STRIDE_LAUNCH_KEY"] = key;
        return StartAsync(info, port, new GuaNetworkBridgeEndpoint(LoopbackUrl(port), key), options, cancellationToken);
    }

    /// <summary>Attach to a manually started loopback bridge without taking ownership of the game.</summary>
    public static Task<StrideGameTestHost> ConnectAsync(int port = 8765, StrideConnectionOptions? options = null,
        CancellationToken cancellationToken = default) =>
        StartAsync(null, port, null, options ?? new(), cancellationToken);

    /// <summary>Attach to an existing authenticated WS or WSS bridge.</summary>
    public static Task<StrideGameTestHost> ConnectAsync(GuaNetworkBridgeEndpoint endpoint,
        StrideConnectionOptions? options = null, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(endpoint);
        return StartAsync(null, endpoint.Address.Port, endpoint, options ?? new(), cancellationToken);
    }

    private static async Task<StrideGameTestHost> StartAsync(ProcessStartInfo? info, int port,
        GuaNetworkBridgeEndpoint? endpoint, StrideConnectionOptions options, CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();
        if (port is < 1 or > 65535) throw new ArgumentOutOfRangeException(nameof(port));
        if (options.ConnectTimeout.TotalMilliseconds is < 1 or > int.MaxValue)
            throw new ArgumentOutOfRangeException(nameof(options.ConnectTimeout));
        if (options.RequestTimeout.TotalMilliseconds is < 1 or > int.MaxValue)
            throw new ArgumentOutOfRangeException(nameof(options.RequestTimeout));
        if (options.ExpectedScreen != null) ArgumentException.ThrowIfNullOrWhiteSpace(options.ExpectedScreen);

        using var startup = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        startup.CancelAfter(options.ConnectTimeout);
        var context = endpoint == null
            ? new GuaWebSocketContext(LoopbackUrl(port), options.RequestTimeout)
            : new GuaWebSocketContext(endpoint, options.RequestTimeout);
        Process? game = null;
        try
        {
            if (info != null)
            {
                game = Process.Start(info) ?? throw new InvalidOperationException("Could not start the Stride game.");
                // A game may echo its environment or arguments. Drain both pipes
                // without retaining their contents or forwarding them to NUnit.
                _ = DrainAsync(game.StandardOutput.BaseStream);
                _ = DrainAsync(game.StandardError.BaseStream);
            }
            var host = new StrideGameTestHost(context, game, port);
            await host.WaitForGameAsync(options, startup, cancellationToken).ConfigureAwait(false);
            return host;
        }
        catch (Exception error)
        {
            try { Close(context, game); }
            catch (Exception cleanup) { error.Data["GuaTeardownFailure"] = cleanup; }
            throw;
        }
    }

    private async Task WaitForGameAsync(StrideConnectionOptions options, CancellationTokenSource startup,
        CancellationToken cancellationToken)
    {
        using var stopWatching = new CancellationTokenSource();
        var watcher = process == null ? Task.CompletedTask : WatchExitAsync(process, startup, stopWatching.Token);
        try
        {
            while (true)
            {
                try
                {
                    await RemoteContext.BindToAdapterAsync("stride", options.ExpectedScreen, startup.Token)
                        .ConfigureAwait(false);
                    startup.Token.ThrowIfCancellationRequested();
                    break;
                }
                catch (Exception error) when (error.GetBaseException() is SocketException { SocketErrorCode: SocketError.ConnectionRefused })
                {
                    await Task.Delay(50, startup.Token).ConfigureAwait(false);
                }
            }
        }
        catch (Exception error)
        {
            // Do not include the peer's error text, a URL, or nested transport exceptions.
            cancellationToken.ThrowIfCancellationRequested();
            if (process is { HasExited: true }) throw new StrideGameExitedException(process.ExitCode);
            if (startup.IsCancellationRequested || error is OperationCanceledException)
                throw new TimeoutException($"Timed out waiting for the first Stride UI frame on port {BridgePort}.");
            throw new InvalidDataException($"Could not authenticate or verify the Stride runtime on port {BridgePort}.");
        }
        finally
        {
            stopWatching.Cancel();
            await watcher.ConfigureAwait(false);
        }
        cancellationToken.ThrowIfCancellationRequested();
        if (process is { HasExited: true }) throw new StrideGameExitedException(process.ExitCode);
    }

    private static async Task WatchExitAsync(Process game, CancellationTokenSource startup, CancellationToken stop)
    {
        try
        {
            await game.WaitForExitAsync(stop).ConfigureAwait(false);
            await startup.CancelAsync().ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
    }

    private static async Task DrainAsync(Stream stream)
    {
        using (stream)
        {
            try { await stream.CopyToAsync(Stream.Null).ConfigureAwait(false); }
            catch (IOException) { }
            catch (ObjectDisposedException) { }
        }
    }

    private static string LoopbackUrl(int port) => $"ws://127.0.0.1:{port}";

    private static int AvailablePort()
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        return ((IPEndPoint)listener.LocalEndpoint).Port;
    }

    private static void Close(GuaWebSocketContext context, Process? game)
    {
        try { context.Dispose(); }
        finally { StopGame(game); }
    }

    private static void StopGame(Process? game)
    {
        if (game == null) return;
        using (game)
        {
            if (game.HasExited) return;
            try { game.Kill(entireProcessTree: true); }
            catch (InvalidOperationException) when (game.HasExited) { return; }
            if (!game.WaitForExit(5000)) throw new TimeoutException("The Stride game did not exit during teardown.");
        }
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref disposed, 1) == 0) Close(RemoteContext, process);
    }

    public ValueTask DisposeAsync()
    {
        Dispose();
        return ValueTask.CompletedTask;
    }
}
