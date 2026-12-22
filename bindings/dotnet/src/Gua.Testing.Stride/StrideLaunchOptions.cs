namespace Gua.Testing.Stride;

public class StrideConnectionOptions
{
    /// <summary>Overall budget through the first published frame, including startup and authentication.</summary>
    public TimeSpan ConnectTimeout { get; init; } = TimeSpan.FromSeconds(30);
    public TimeSpan RequestTimeout { get; init; } = TimeSpan.FromSeconds(5);
    public string? ExpectedScreen { get; init; }
}

public sealed class StrideLaunchOptions : StrideConnectionOptions
{
    /// <summary>Defaults to the directory containing the game executable.</summary>
    public string? WorkingDirectory { get; init; }
    public IReadOnlyList<string> Arguments { get; init; } = [];
    public IReadOnlyDictionary<string, string> EnvironmentVariables { get; init; } = new Dictionary<string, string>();

    /// <summary>Loopback port passed as GUA_BRIDGE_PORT. Null selects an available port.</summary>
    public int? BridgePort { get; init; }
}
