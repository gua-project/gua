using System.Text.Json;
using Gua.Core;
using Gua.Testing;
using NUnit.Framework;
using StbImageSharp;

namespace Gua.Stride.Tests;

[TestFixture, NonParallelizable]
public sealed class RenderedBoundsTests
{
    [TestCase(960, 540, 0)]
    [TestCase(1024, 768, 1)]
    [Explicit("Run the two desktop sample instances described in examples/dotnet-stride/README.md.")]
    public void BackBufferMatchesPublishedBounds(int width, int height, int portOffset)
    {
        var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT") ?? "8765") + portOffset;
        using var client = new GuaWebSocketContext($"ws://127.0.0.1:{port}");
        Assert.That(client.GetVersion().AdapterVersions!.ContainsKey("stride"), Is.True);
        using var document = JsonDocument.Parse(client.GetUiTreeJson());
        var tree = document.RootElement;
        Assert.That(tree.GetProperty("screen").GetString(), Is.EqualTo("counter"));
        var nodes = tree.GetProperty("nodes").EnumerateArray().ToArray();
        Assert.That(nodes, Has.Length.EqualTo(7));
        var frame = tree.GetProperty("frameSequence").GetUInt64();
        var shot = client.CaptureScreenshot(TimeSpan.FromSeconds(5), frame);
        Assert.That(shot.RequestId, Is.Positive);
        Assert.That(shot.SessionEpoch, Is.EqualTo(tree.GetProperty("sessionEpoch").GetUInt64()));
        Assert.That(shot.FrameSequence, Is.GreaterThan(frame));
        var png = shot.DecodePng();
        var image = ImageResult.FromMemory(png, ColorComponents.RedGreenBlue);
        Assert.That((shot.Width, shot.Height), Is.EqualTo((width, height)));
        Assert.That((image.Width, image.Height), Is.EqualTo((width, height)));
        var path = Path.Combine(TestContext.CurrentContext.WorkDirectory, $"stride-{width}x{height}.png");
        File.WriteAllBytes(path, png);
        TestContext.AddTestAttachment(path);

        // Measure each solid fill independently of layout and of the published rectangles.
        Check("panel", "Menu", 31, 43, 67);
        Check("button", "Increment", 0, 127, 121);
        Check("textbox", "Player", 55, 76, 113);

        void Check(string role, string label, int red, int green, int blue)
        {
            var node = nodes.Single(n => n.GetProperty("role").GetString() == role && n.GetProperty("label").GetString() == label);
            var bounds = node.GetProperty("bounds").Deserialize<GuaBounds>();
            int left = width, top = height, right = 0, bottom = 0;
            for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
            {
                int offset = (y * width + x) * 3;
                // Allow color conversion and quantization by the graphics backend.
                if (Math.Abs(image.Data[offset] - red) > 5 || Math.Abs(image.Data[offset + 1] - green) > 5 ||
                    Math.Abs(image.Data[offset + 2] - blue) > 5) continue;
                left = Math.Min(left, x);
                right = Math.Max(right, x + 1);
                top = Math.Min(top, y);
                bottom = Math.Max(bottom, y + 1);
            }
            Assert.That(right > left && bottom > top, Is.True, $"Missing {role} fill");
            TestContext.WriteLine($"{role} pixels [{left}, {top}, {right}, {bottom}] vs {node.GetProperty("bounds")}");
            Assert.That(bounds.X, Is.EqualTo(left).Within(1), role);
            Assert.That(bounds.Y, Is.EqualTo(top).Within(1), role);
            Assert.That(bounds.X + bounds.Width, Is.EqualTo(right).Within(1), role);
            Assert.That(bounds.Y + bounds.Height, Is.EqualTo(bottom).Within(1), role);
        }
    }
}
