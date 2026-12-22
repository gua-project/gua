using System.Net;
using System.Net.Sockets;
using System.Runtime.CompilerServices;
using System.Text.Json;
using Gua.Core;
using Gua.Testing;
using NUnit.Framework;
using Stride.Core.Mathematics;
using Stride.Engine;
using Stride.Rendering;
using Stride.UI;
using Stride.UI.Controls;
using Stride.UI.Events;
using Stride.UI.Panels;

namespace Gua.Stride.Tests;

[TestFixture, NonParallelizable]
public sealed class StrideUiAdapterTests
{
    private StrideUiAdapter adapter = null!;
    private UIComponent ui = null!;
    private Grid panel = null!;
    private Button button = null!;
    private TextBlock counter = null!;
    private EditText editor = null!;

    [SetUp]
    public void SetUp()
    {
        adapter = new StrideUiAdapter();
        button = new Button { Name = "Add", Content = new TextBlock { Text = "Increment" } };
        counter = new TextBlock { Text = "0" };
        editor = new EditText { Name = "Player", Text = "Guest" };
        panel = new Grid { Name = "Menu", Children = { button, counter, editor } };
        ui = new UIComponent { Page = new UIPage { RootElement = panel } };
    }

    [TearDown]
    public void TearDown() => adapter.Dispose();

    private void Frame() => adapter.Publish([ui], 1280, 720, "counter");
    private JsonElement Snapshot() => JsonSerializer.Deserialize<JsonElement>(adapter.Runtime.GetUiTreeJson());
    private static string Id(JsonElement node) => node.GetProperty("id").GetString()!;
    private static JsonElement Single(JsonElement tree, string role) =>
        tree.GetProperty("nodes").EnumerateArray().Single(n => n.GetProperty("role").GetString() == role);

    private ulong Enqueue(GuaActionRequest request)
    {
        Assert.That(adapter.Runtime.EnqueueAction(request, out var id), Is.EqualTo(GuaActionError.None));
        Assert.That(id, Is.Positive);
        return id;
    }

    private void ExpectResult(ulong id, string node, GuaActionType action, GuaActionError error)
    {
        Assert.That(adapter.Runtime.TryPollActionEvent(id, out var result), Is.True);
        Assert.That((result.RequestId, result.NodeId, result.Action), Is.EqualTo((id, node, action)));
        Assert.That((result.Succeeded, result.Error), Is.EqualTo((error == GuaActionError.None, error)));
        Assert.That(adapter.Runtime.TryPollActionEvent(id, out _), Is.False);
    }

    [Test]
    public void ReflectsVisualHierarchyWithoutPublishingWorldUiOrUnsupportedActions()
    {
        var world = new UIComponent { IsFullScreen = false, Page = new UIPage { RootElement = new Button() } };
        adapter.Publish([ui, world, new UIComponent()], 1280, 720, "counter");
        var tree = Snapshot();
        Assert.That(tree.GetProperty("nodes").GetArrayLength(), Is.EqualTo(5));
        Assert.That(tree.GetProperty("screen").GetString(), Is.EqualTo("counter"));
        var root = Single(tree, "panel");
        Assert.That(root.TryGetProperty("parentId", out _), Is.False);
        Assert.That(root.TryGetProperty("state", out _), Is.False);
        var add = Single(tree, "button");
        Assert.That(add.GetProperty("parentId").GetString(), Is.EqualTo(Id(root)));
        Assert.That(add.GetProperty("label").GetString(), Is.EqualTo("Increment"));
        Assert.That(add.GetProperty("state").TryGetProperty("checked", out _), Is.False);
        var caption = tree.GetProperty("nodes").EnumerateArray().Single(n =>
            n.TryGetProperty("parentId", out var parent) && parent.GetString() == Id(add));
        Assert.That(caption.GetProperty("text").GetString(), Is.EqualTo("Increment"));
        var input = Single(tree, "textbox");
        Assert.That(input.GetProperty("label").GetString(), Is.EqualTo("Player"));
        Assert.That(input.GetProperty("value").GetString(), Is.EqualTo("Guest"));
        foreach (var view in new[] { tree, JsonSerializer.Deserialize<JsonElement>(adapter.Runtime.GetPlayerUiTreeJson()) })
        {
            Assert.That(Single(view, "button").GetProperty("actions").GetRawText(), Is.EqualTo("[\"click\"]"));
            Assert.That(Single(view, "textbox").GetProperty("actions").GetRawText(), Is.EqualTo("[\"set_value\"]"));
        }
        Assert.That(adapter.Runtime.EnqueueAction(new(GuaActionType.Focus, Id(add)), out _), Is.EqualTo(GuaActionError.Unsupported));
        Assert.That(adapter.Runtime.EnqueuePlayerAction(new(GuaActionType.PressKey, Id(input), Key: "Enter"), out _),
            Is.EqualTo(GuaActionError.Unsupported));
        Assert.That(adapter.Runtime.EnqueueAction(new(GuaActionType.PressKey, Key: "Enter"), out _), Is.EqualTo(GuaActionError.Unsupported));
        Frame();
        Assert.That(Snapshot().GetProperty("revision").GetUInt64(), Is.EqualTo(tree.GetProperty("revision").GetUInt64()));
        ui.Enabled = false;
        Frame();
        Assert.That(Snapshot().GetProperty("nodes").GetArrayLength(), Is.Zero);
    }

    [TestCase(Visibility.Hidden, 1f)]
    [TestCase(Visibility.Collapsed, 1f)]
    [TestCase(Visibility.Visible, 0f)]
    public void HiddenCaptionDoesNotLeakThroughThePlayerButton(Visibility visibility, float opacity)
    {
        var caption = (TextBlock)button.Content;
        caption.Visibility = visibility;
        caption.Opacity = opacity;
        Frame();
        var first = JsonSerializer.Deserialize<JsonElement>(adapter.Runtime.GetPlayerUiTreeJson());
        var add = Single(first, "button");
        Assert.That(add.GetProperty("label").GetString(), Is.EqualTo(button.Name));
        Assert.That(add.TryGetProperty("text", out _), Is.False);
        caption.Text = "Concealed";
        Frame();
        var player = JsonSerializer.Deserialize<JsonElement>(adapter.Runtime.GetPlayerUiTreeJson());
        Assert.That(player.GetRawText(), Does.Not.Contain(caption.Text));
        Assert.That(player.GetProperty("revision").GetUInt64(), Is.EqualTo(first.GetProperty("revision").GetUInt64()));
        caption.Visibility = Visibility.Visible;
        caption.Opacity = 1;
        Frame();
        var visible = JsonSerializer.Deserialize<JsonElement>(adapter.Runtime.GetPlayerUiTreeJson());
        Assert.That(Single(visible, "button").GetProperty("label").GetString(), Is.EqualTo(caption.Text));
        Assert.That(visible.GetProperty("revision").GetUInt64(), Is.GreaterThan(player.GetProperty("revision").GetUInt64()));
    }

    private GuaWebSocketContext Connect()
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var port = ((IPEndPoint)listener.LocalEndpoint).Port;
        listener.Stop();
        Assert.That(adapter.Runtime.StartInspectorBridge(port), Is.True);
        return new GuaWebSocketContext(adapter.Runtime.InspectorBridgeUrl);
    }

    [Test]
    public void LoopbackClickAndEditUseRoutedEventsOnceOnTheGameThread()
    {
        var thread = Environment.CurrentManagedThreadId;
        var events = new List<(UIElement source, int thread)>();
        panel.AddHandler(ButtonBase.ClickEvent, (_, e) =>
        {
            events.Add((e.Source, Environment.CurrentManagedThreadId));
            counter.Text = (int.Parse(counter.Text) + 1).ToString();
        });
        editor.TextChanged += (_, e) => events.Add((e.Source, Environment.CurrentManagedThreadId));
        Frame();
        using var client = Connect();
        var version = client.GetVersion();
        Assert.That(version.AdapterVersions!["stride"], Is.Not.Empty);
        Assert.That(version.Capabilities, Has.None.EqualTo("world_object_tree_v1"));
        Assert.That(version.Capabilities.Any(c => c.Contains("input") || c.StartsWith("virtual_clock")), Is.False);
        var add = client.FindNodeByRole("button", "Increment");
        var player = client.FindNodeByRole("textbox", "Player");
        Assert.That(client.EnqueueAction(new(GuaActionType.Click, add), out var click), Is.EqualTo(GuaActionError.None));
        Assert.That(client.EnqueueAction(new(GuaActionType.SetValue, player, "佐藤"), out var edit), Is.EqualTo(GuaActionError.None));
        Assert.That(click, Is.Positive);
        Assert.That(edit, Is.GreaterThan(click));
        Assert.That(events, Is.Empty);
        Assert.That(client.TryPollActionEvent(click, out _), Is.False);
        Frame();
        Assert.That(client.TryPollActionEvent(click, out var clicked), Is.True);
        Assert.That((clicked.RequestId, clicked.NodeId, clicked.Action, clicked.Succeeded),
            Is.EqualTo((click, add, GuaActionType.Click, true)));
        Assert.That(counter.Text, Is.EqualTo("1"));
        Frame();
        Assert.That(client.TryPollActionEvent(edit, out var edited), Is.True);
        Assert.That((edited.RequestId, edited.NodeId, edited.Action, edited.Succeeded),
            Is.EqualTo((edit, player, GuaActionType.SetValue, true)));
        Frame();
        var observed = JsonSerializer.Deserialize<JsonElement>(client.GetUiTreeJson());
        Assert.That(observed.GetProperty("nodes").EnumerateArray().Count(n => n.GetProperty("label").GetString() == "1"), Is.EqualTo(1));
        Assert.That(Single(observed, "textbox").GetProperty("value").GetString(), Is.EqualTo("佐藤"));
        Assert.That(events, Is.EqualTo(new (UIElement, int)[] { (button, thread), (editor, thread) }));
        Assert.That(client.GetContextStatus().UnconsumedEventCount, Is.Zero);
    }

    [Test]
    public void ResetWhileReflectingDoesNotPublishHalfATreeOrBreakTheNextFrame()
    {
        Frame();
        using var client = Connect();
        IEnumerable<UIComponent> DuringReset()
        {
            yield return ui;
            var reset = client.Reset();
            Assert.That(reset.Result, Is.EqualTo(GuaResetResult.Succeeded));
            yield return new UIComponent { Page = new UIPage { RootElement = new Button() } };
        }
        adapter.Publish(DuringReset(), 1280, 720);
        Assert.That(client.GetContextStatus().NodeCount, Is.Zero);
        Frame();
        Assert.That(client.GetContextStatus().NodeCount, Is.EqualTo(5));
        Assert.That(client.FindNodeByRole("button", "Increment"), Is.Not.Empty);
    }

    [Test]
    public void ResetDuringClickDiscardsOnlyTheOldCompletion()
    {
        Frame();
        using var client = Connect();
        var add = client.FindNodeByRole("button", "Increment");
        var calls = 0;
        GuaResetReport? report = null;
        button.Click += (_, _) =>
        {
            if (++calls == 1) report = client.Reset();
        };
        var first = Enqueue(new(GuaActionType.Click, add));
        Frame();
        Assert.That(report?.Result, Is.EqualTo(GuaResetResult.Succeeded));
        Assert.That(report!.DiscardedInFlightRequestCount, Is.EqualTo(1));
        Assert.That(client.TryPollActionEvent(first, out _), Is.False);
        Assert.That(client.GetContextStatus().IsClean, Is.True);
        Frame();
        Assert.That(adapter.Runtime.EnqueueAction(new(GuaActionType.Focus, add), out _), Is.EqualTo(GuaActionError.Unsupported));
        var second = Enqueue(new(GuaActionType.Click, add));
        Frame();
        ExpectResult(second, add, GuaActionType.Click, GuaActionError.None);
        Assert.That(calls, Is.EqualTo(2));
    }

    [Test]
    public void OversizedUtf8EditCannotApplyATruncatedValue()
    {
        Frame();
        var node = Id(Single(Snapshot(), "textbox"));
        var calls = 0;
        editor.TextChanged += (_, _) => calls++;
        var limit = new string('界', 85);
        var invalid = Enqueue(new(GuaActionType.SetValue, node, limit + "X"));
        var valid = Enqueue(new(GuaActionType.SetValue, node, limit));
        Frame();
        ExpectResult(invalid, node, GuaActionType.SetValue, GuaActionError.InvalidValue);
        Assert.That((calls, editor.Text), Is.EqualTo((0, "Guest")));
        Frame();
        ExpectResult(valid, node, GuaActionType.SetValue, GuaActionError.None);
        Assert.That((calls, editor.Text), Is.EqualTo((1, limit)));
    }

    [Test]
    public void ClickReplacingPageInvalidatesTheNextQueuedEdit()
    {
        var replacement = new EditText { Name = editor.Name, Id = editor.Id, Text = "New" };
        button.Click += (_, _) => ui.Page = new UIPage { RootElement = replacement };
        Frame();
        var add = Id(Single(Snapshot(), "button"));
        var old = Id(Single(Snapshot(), "textbox"));
        var first = Enqueue(new(GuaActionType.Click, add));
        var second = Enqueue(new(GuaActionType.SetValue, old, "Unexpected"));
        Frame();
        ExpectResult(first, add, GuaActionType.Click, GuaActionError.None);
        Assert.That(adapter.Runtime.TryPollActionEvent(second, out _), Is.False);
        Frame();
        ExpectResult(second, old, GuaActionType.SetValue, GuaActionError.NodeNotFound);
        Assert.That(Id(Single(Snapshot(), "textbox")), Is.Not.EqualTo(old));
        Assert.That((editor.Text, replacement.Text), Is.EqualTo(("Guest", "New")));
    }

    [TestCase(false, GuaActionError.Disabled)]
    [TestCase(true, GuaActionError.Hidden)]
    public void QueuedActionRechecksAncestors(bool hide, GuaActionError error)
    {
        var calls = 0;
        button.Click += (_, _) => calls++;
        Frame();
        var node = Id(Single(Snapshot(), "button"));
        var request = new GuaActionRequest(GuaActionType.Click, node);
        var id = Enqueue(request);
        if (hide) panel.Visibility = Visibility.Hidden;
        else panel.IsEnabled = false;
        Frame();
        Assert.That(Single(Snapshot(), "button").GetProperty(hide ? "visible" : "enabled").GetBoolean(), Is.False);
        ExpectResult(id, node, request.Action, error);
        Assert.That(adapter.Runtime.EnqueueAction(request, out _), Is.EqualTo(error));
        panel.Visibility = Visibility.Visible;
        panel.IsEnabled = true;
        Frame();
        Assert.That(calls, Is.Zero);
    }

    [Test]
    public void ReplacementWithSameNameAndGuidCannotInheritQueuedClicks()
    {
        var calls = 0;
        button.Click += (_, _) => calls++;
        Frame();
        var old = Id(Single(Snapshot(), "button"));
        var first = Enqueue(new(GuaActionType.Click, old));
        var second = Enqueue(new(GuaActionType.Click, old));
        var replacement = new Button { Name = button.Name, Id = button.Id };
        replacement.Click += (_, _) => calls++;
        panel.Children.Remove(button);
        panel.Children.Add(replacement);
        Frame();
        ExpectResult(first, old, GuaActionType.Click, GuaActionError.NodeNotFound);
        Frame();
        ExpectResult(second, old, GuaActionType.Click, GuaActionError.NodeNotFound);
        Assert.That(Id(Single(Snapshot(), "button")), Is.Not.EqualTo(old));
        Assert.That(calls, Is.Zero);
        button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        Assert.That(adapter.Runtime.TryPollEvent(out _), Is.False);
        ui.Page = new UIPage { RootElement = new TextBlock { Text = "Done" } };
        adapter.Publish([ui], 1280, 720, "done");
        var tree = Snapshot();
        Assert.That(tree.GetProperty("screen").GetString(), Is.EqualTo("done"));
        Assert.That(tree.GetProperty("nodes").GetArrayLength(), Is.EqualTo(1));
        Assert.That(Single(tree, "text").GetProperty("text").GetString(), Is.EqualTo("Done"));
    }

    [Test]
    public void WrongThreadCannotPublishOrConsume()
    {
        Frame();
        var add = Id(Single(Snapshot(), "button"));
        var request = Enqueue(new(GuaActionType.Click, add));
        var calls = 0;
        button.Click += (_, _) => calls++;
        Exception? failure = null;
        var worker = new Thread(() =>
        {
            try { Frame(); }
            catch (Exception e) { failure = e; }
        });
        worker.Start();
        worker.Join();
        Assert.That(failure, Is.TypeOf<InvalidOperationException>().With.Message.Contains("game thread"));
        Assert.That(calls, Is.Zero);
        Frame();
        ExpectResult(request, add, GuaActionType.Click, GuaActionError.None);
        Assert.That(calls, Is.EqualTo(1));
    }

    [TestCase(ResolutionStretch.FixedWidthAdaptableHeight, 400, 320, 200, 160)]
    [TestCase(ResolutionStretch.FixedHeightAdaptableWidth, 375, 300, 250, 200)]
    [TestCase(ResolutionStretch.FixedWidthFixedHeight, 400, 300, 200, 200)]
    public void ProjectsArrangedControlInPhysicalPixels(ResolutionStretch stretch, float x, float y, float w, float h)
    {
        var root = new Grid { Children = { new Button { Width = 160, Height = 128 } } };
        ui.Page = new UIPage { RootElement = root };
        ui.Resolution = new Vector3(800, 512, 1000);
        ui.ResolutionStretch = stretch;
        root.Measure(ui.Resolution);
        root.Arrange(ui.Resolution, false);
        var matrix = Matrix.Translation(-ui.Resolution / 2);
        ((IUIElementUpdate)root).UpdateWorldMatrix(ref matrix, true);
        ((IUIElementUpdate)root).UpdateElementState(0);
        adapter.Publish([ui], 1000, 800);
        var bounds = Single(Snapshot(), "button").GetProperty("bounds").Deserialize<GuaBounds>();
        Assert.That((bounds.X, bounds.Y, bounds.Width, bounds.Height), Is.EqualTo((x, y, w, h)));
    }

    [Test]
    public void ReadOnlyAndSensitiveEditsDoNotLeakValues()
    {
        Frame();
        var node = Id(Single(Snapshot(), "textbox"));
        var edit = new GuaActionRequest(GuaActionType.SetValue, node, "private-value", Sensitive: true);
        var denied = Enqueue(edit);
        editor.IsReadOnly = true;
        Frame();
        ExpectResult(denied, node, edit.Action, GuaActionError.Disabled);
        Assert.That(editor.Text, Is.EqualTo("Guest"));
        editor.IsReadOnly = false;
        Frame();
        var accepted = Enqueue(edit);
        Frame();
        Assert.That(adapter.Runtime.TryPollActionEvent(accepted, out var result), Is.True);
        Assert.That((result.RequestId, result.Succeeded, result.Sensitive, result.Value), Is.EqualTo((accepted, true, true, "")));
        Assert.That(editor.Text, Is.EqualTo(edit.Value));
        Frame();
        var input = Single(Snapshot(), "textbox");
        Assert.That(input.TryGetProperty("value", out _), Is.False);
        Assert.That(input.TryGetProperty("text", out _), Is.False);
        Assert.That(adapter.Runtime.GetDiagnosticsJson(), Does.Not.Contain(edit.Value));
        var password = new EditText { Name = "Password", InputType = EditText.InputTypeFlags.Password, Text = "other-private" };
        ui.Page = new UIPage { RootElement = password };
        Frame();
        Assert.That(adapter.Runtime.GetUiTreeJson(), Does.Not.Contain(password.Text));
    }

    [Test]
    public void RestartAndRepeatedFramesKeepOneHostClickSubscription()
    {
        for (int i = 0; i < 2; ++i)
        {
            Frame();
            Frame();
            var id = Id(Single(Snapshot(), "button"));
            button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            Assert.That(adapter.Runtime.TryPollEvent(out var seen), Is.True);
            Assert.That(seen.NodeId, Is.EqualTo(id));
            Assert.That(adapter.Runtime.TryPollEvent(out _), Is.False);
            adapter.Dispose();
            adapter.Dispose();
            Assert.DoesNotThrow(() => button.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent)));
            if (i == 0) adapter = new StrideUiAdapter();
        }
    }

    [TestCase(false)]
    [TestCase(true)]
    public void RetainedButtonDoesNotKeepOldAdapterAlive(bool removedBeforeDispose)
    {
        var previous = ObserveAndDispose(ui, removedBeforeDispose);
        GC.Collect();
        GC.WaitForPendingFinalizers();
        GC.Collect();
        Assert.That(previous.IsAlive, Is.False);
        GC.KeepAlive(button);
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    private static WeakReference ObserveAndDispose(UIComponent component, bool remove)
    {
        using var instance = new StrideUiAdapter();
        instance.Publish([component], 1280, 720);
        if (remove) instance.Publish([], 1280, 720);
        return new WeakReference(instance);
    }
}
