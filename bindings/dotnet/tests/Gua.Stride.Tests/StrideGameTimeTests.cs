using Gua.Testing.Stride;
using NUnit.Framework;

namespace Gua.Stride.Tests;

[TestFixture, NonParallelizable]
public sealed class StrideGameTimeTests
{
    [TestCase(false), TestCase(true), Explicit("Requires the prebuilt Windows sample and a Direct3D 11 display.")]
    public async Task FixedGameTime(bool enabled)
    {
        var executable = Environment.GetEnvironmentVariable("GUA_STRIDE_SAMPLE")
            ?? throw new InvalidOperationException("Set GUA_STRIDE_SAMPLE to GuaStrideSample.exe.");
        await using var host = await StrideGameTestHost.LaunchAsync(executable, new StrideLaunchOptions
        {
            ExpectedScreen = "counter",
            EnvironmentVariables = new Dictionary<string, string> { ["GUA_GAME_TIME_FIXTURE"] = enabled ? "1" : "0" },
        });
        await Gua.Integration.GameTimeScenario.Run(host.Context, () => host.RemoteContext.CreateGuardedDispatchSession(), enabled);
    }
}
