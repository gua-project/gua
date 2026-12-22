using System.Diagnostics;
using Gua.Core;
using NUnit.Framework;

namespace Gua.Testing.Stride.Tests;

[TestFixture, NonParallelizable]
public sealed class CounterTests
{
    [Test, Explicit("Requires the prebuilt #250 desktop sample and a Windows Direct3D 11 display.")]
    public async Task IncrementUpdatesOnlyTheSelectedGame()
    {
        var executable = Environment.GetEnvironmentVariable("GUA_STRIDE_SAMPLE")
            ?? throw new InvalidOperationException("Set GUA_STRIDE_SAMPLE to GuaStrideSample.exe.");
        var native = Environment.GetEnvironmentVariable("GUA_STRIDE_SAMPLE_NATIVE");
        var options = new StrideLaunchOptions
        {
            ExpectedScreen = "counter",
            Arguments = ["960", "540"],
            EnvironmentVariables = native == null ? new Dictionary<string, string>() :
                new Dictionary<string, string> { ["GUA_NATIVE_DIR"] = native, ["GUA_RUNTIME_NATIVE_DIR"] = native },
        };
        await using var first = await StrideGameTestHost.LaunchAsync(executable, options);
        using var process = Process.GetProcessById(first.ProcessId!.Value);
        await using (var second = await StrideGameTestHost.LaunchAsync(executable, options))
        {
            Assert.That(second.ProcessId, Is.Not.EqualTo(first.ProcessId));
            Assert.That(second.BridgePort, Is.Not.EqualTo(first.BridgePort));
            var ui = GuaAssertions.Query(first.Context);
            var count = ui.ByRole("text", "Count 0").Get().ToBeVisible();
            var increment = ui.ByRole("button", "Increment");
            var buttonId = increment.Get().Id;
            var completed = await increment.ClickAsync(timeout: TimeSpan.FromSeconds(5));
            Assert.That(completed.RequestId, Is.Positive);
            Assert.That(completed.SessionEpoch, Is.Positive);
            Assert.That(completed.FrameSequence, Is.Positive);
            Assert.That((completed.Action, completed.NodeId, completed.Succeeded, completed.Error),
                Is.EqualTo((GuaActionType.Click, buttonId, true, GuaActionError.None)));
            var updated = await count.WaitForTextAsync("Count 1", TimeSpan.FromSeconds(5));
            Assert.That(updated.Snapshot.SessionEpoch, Is.EqualTo(completed.SessionEpoch));
            Assert.That(updated.Snapshot.FrameSequence, Is.GreaterThan(completed.FrameSequence!.Value));
            updated.ToBeVisible().ToHaveText("Count 1");
            GuaAssertions.Query(second.Context).ByRole("text", "Count 0").Get().ToBeVisible();
            TestContext.WriteLine($"PID {first.ProcessId}, request {completed.RequestId}, frames {completed.FrameSequence} -> {updated.Snapshot.FrameSequence}. PID {second.ProcessId} stayed at Count 0.");
        }
        await first.DisposeAsync();
        Assert.That(process.HasExited, Is.True);
    }
}
