using System.Net;
using System.Net.Sockets;
using System.Text.Json;
using Gua.Core;
using Gua.Runtime;
using Gua.Testing;
using NUnit.Framework;

namespace Gua.Selector.Tests;

[TestFixture, NonParallelizable]
public sealed class CompositeUiTests
{
    private const string Folder = "saves/item/folder~1a~0";
    private const string Slot = "saves/item/slot-7";

    private static GuaWebSocketContext Connect(GuaRuntime runtime)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var port = ((IPEndPoint)listener.LocalEndpoint).Port;
        listener.Stop();
        Assert.That(runtime.StartInspectorBridge(port), Is.True);
        return new GuaWebSocketContext($"ws://127.0.0.1:{port}");
    }

    private static void Publish(Action<GuaNodeDescriptor> register, bool open = false, ulong lifetime = 1)
    {
        register(new("saves", "tree", "Saves", new(0, 0, 200, 80)) { Lifetime = 1 });
        register(new(Folder, "treeitem", "Folder", new(0, 0, 200, 20), ParentId: "saves", Selected: false)
            { Expanded = open, Lifetime = lifetime });
        register(new(Slot, "treeitem", "Save 7", new(0, 20, 200, 20), ParentId: Folder, Selected: false)
            { BoundsUnknown = !open, Lifetime = 2 });
        register(new("private", "treeitem", "Secret", default, ParentId: "saves", Selected: false,
            AgentPolicy: new(Exposure: GuaAgentExposure.Private)) { Lifetime = 3 });
        register(new("dialog", "dialog", "Delete save?", new(0, 100, 100, 30)) { Modal = true, Lifetime = 4 });
    }

    [Test]
    public void LocalDefaultsRespectCompiledProfile()
    {
        using var context = new GuaContext();
        context.BeginFrame("saves");
        Publish(context.RegisterNode);
        Assert.That(context.TryEndFrame(), Is.True);
        var debug = context.GetUiTreeJson().Contains("Secret", StringComparison.Ordinal);
        if (Environment.GetEnvironmentVariable("GUA_EXPECT_PLAYER_ONLY") == "1")
            Assert.That(debug, Is.False, "Player-only build leaked a private node");
        var profile = debug ? GuaObservationProfile.Debug : GuaObservationProfile.Player;
        Assert.That(context.GetUiTreeV3Json(), Is.EqualTo(context.GetUiTreeV3Json(profile)));
        Assert.That(context.EnqueueAction(new(GuaActionType.Expand, Folder), out var id), Is.EqualTo(GuaActionError.None));
        Assert.That(id, Is.Positive);
        if (!debug)
        {
            Assert.Throws<ArgumentOutOfRangeException>(() => context.GetUiTreeV3Json(GuaObservationProfile.Debug));
            Assert.That(context.TryConsumeNextAction(out _, GuaObservationProfile.Debug), Is.False);
        }
        Assert.That(context.TryConsumeNextAction(out var request), Is.True);
        Assert.That((request.RequestId, request.Action, request.NodeId), Is.EqualTo((id, GuaActionType.Expand, Folder)));
        Assert.That(context.EmitActionResult(new(id, request.Action, true, GuaActionError.None, Folder, "", false)), Is.True);
        Assert.That(context.TryPollActionEvent(id, out var receipt), Is.True);
        Assert.That((receipt.RequestId, receipt.Succeeded), Is.EqualTo((id, true)));
        Assert.That(context.TryPollActionEvent(id, out _), Is.False);
    }

    [Test]
    public void SelectionWaitKeepsTreeItemIdentity()
    {
        using var context = new GuaContext();
        context.BeginFrame("saves");
        Publish(context.RegisterNode);
        Assert.That(context.TryEndFrame(), Is.True);
        var result = GuaAssertions.GetByRole(context, "treeitem", "Folder")
            .WaitUntilSelected(false, TimeSpan.Zero).ToBeSelected(false).Snapshot;
        Assert.That((result.Id, result.Role, result.Expanded), Is.EqualTo((Folder, "treeitem", false)));
    }

    [Test]
    public void ManagedDescriptorProjectsStateAndInvalidatesReplacedBinding()
    {
        using var context = new GuaContext();
        context.BeginFrame("saves");
        Publish(context.RegisterNode);
        Assert.That(context.TryEndFrame(), Is.True);
        Assert.That(context.GetUiTreeJson(), Does.Not.Contain("treeitem").And.Not.Contain("expanded").And.Not.Contain("modal"));
        Assert.That(context.GetUiTreeV3Json(GuaObservationProfile.Player), Does.Not.Contain("Secret").And.Not.Contain("private"));
        var query = GuaAssertions.Query(context);
        query.ByRole("treeitem", "Folder").WhereExpanded(false).Get().ToBeExpanded(false);
        query.ByRole("dialog").WhereModal().Get().ToBeModal();
        query.ById("dialog").Get().ToBeModal();
        Assert.Throws<InvalidOperationException>(() => query.ById("dialog").Get().Select());
        Assert.That(context.TryConsumeNextAction(out _), Is.False);
        Assert.That(context.EnqueueAction(new(GuaActionType.Select, Folder), out var self), Is.EqualTo(GuaActionError.None));
        Assert.That(context.TryConsumeNextAction(out var request), Is.True);
        Assert.That((request.RequestId, request.NodeId, request.Value), Is.EqualTo((self, Folder, Folder)));
        Assert.That(context.EmitActionResult(new(self, request.Action, true, GuaActionError.None, Folder, "", false)), Is.True);
        Assert.That(context.TryPollActionEvent(self, out var selected), Is.True);
        Assert.That(selected.RequestId, Is.EqualTo(self));
        var hidden = query.Within(Folder).ById(Slot).Get().ToBeHidden().Snapshot;
        Assert.That(hidden.KnownBounds, Is.EqualTo(GuaBoundsKnownState.None));
        Assert.That(hidden.Expanded, Is.Null);
        Assert.That(context.EnqueueAction(new(GuaActionType.Select, Slot, Slot), out var receipt), Is.EqualTo(GuaActionError.Hidden));
        Assert.That(receipt, Is.Zero);
        var id = query.ById(Folder).Get().Expand();
        Assert.That(id, Is.Positive);
        context.BeginFrame("saves");
        Publish(context.RegisterNode, true, 99);
        Assert.That(context.TryEndFrame(), Is.True);
        Assert.That(context.TryConsumeNextAction(out _), Is.False);
        Assert.That(context.TryPollActionEvent(id, out var failed), Is.True);
        Assert.That((failed.RequestId, failed.Action, failed.Succeeded, failed.Error),
            Is.EqualTo((id, GuaActionType.Expand, false, GuaActionError.NodeNotFound)));
        Assert.That(context.TryPollActionEvent(id, out _), Is.False);
        Assert.That(context.EnqueueAction(new(GuaActionType.Expand, Slot), out _), Is.EqualTo(GuaActionError.Unsupported));
        Assert.That(context.EnqueueAction(new(GuaActionType.Select, Slot, Folder), out _), Is.EqualTo(GuaActionError.InvalidValue));
    }

    [Test]
    public void HostAdvertisesOnlyImplementedGroupsAndRejectsPartialFrames()
    {
        using var host = new GuaRuntime();
        Assert.Throws<ArgumentOutOfRangeException>(() => host.EnableCompositeUi((GuaUiFeatures)64));
        host.EnableCompositeUi(GuaUiFeatures.Dialog);
        host.BeginFrame("confirm");
        host.RegisterNode(new("dialog", "dialog", "Confirm", default) { Modal = true, Lifetime = 1 });
        Assert.That(host.TryEndFrame(), Is.True);
        using var client = Connect(host);
        var features = client.GetVersion().Capabilities;
        Assert.That(features, Does.Contain("semantic_ui_tree_v3").And.Contain("ui_dialog_v1")
            .And.Not.Contain("ui_popup_menu_v1").And.Not.Contain("ui_tree_items_v1"));
        GuaAssertions.Query(client).ByRole("dialog").WhereModal().Get().ToBeModal();
        Assert.That(client.EnqueueAction(new(GuaActionType.Expand, Folder), out var id), Is.EqualTo(GuaActionError.Unsupported));
        Assert.That(id, Is.Zero);
        using var guarded = client.CreateGuardedDispatchSession();
        var sent = false;
        var rejection = guarded.SendUi(new(1, GuaObservationProfile.Debug, 1, guarded.SourceId),
            new(GuaActionType.Collapse, Folder), () => sent = true);
        Assert.That((rejection.State, rejection.Error, sent), Is.EqualTo((GuaRemoteDispatchState.Rejected, "unsupported", false)));
        Assert.That(rejection.RequestId, Is.Null);
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
        host.BeginFrame("invalid");
        host.RegisterNode(new("partial", "button", "Partial", default) { Lifetime = 2 });
        Assert.Throws<InvalidOperationException>(() =>
            host.RegisterNode(new("saves", "tree", "Saves", default) { Lifetime = 3 }));
        Assert.That(host.TryEndFrame(), Is.False);
        Assert.That(client.GetUiTreeV3Json(), Does.Contain("Confirm").And.Not.Contain("Partial"));
    }

    [Test]
    public void LegacyItemSelectionWithoutValueDoesNotExtendToTreeOrParentControls()
    {
        using var host = new GuaRuntime();
        host.EnableCompositeUi();
        host.BeginFrame("saves");
        Publish(host.RegisterNode);
        host.RegisterNode(new("tabs", "tablist", "Tabs", default));
        host.RegisterNode(new("tab", "tab", "First", default, ParentId: "tabs"));
        host.RegisterNode(new("list", "list", "List", default));
        host.RegisterNode(new("item", "listitem", "First", default, ParentId: "list"));
        Assert.That(host.TryEndFrame(), Is.True);
        using var client = Connect(host);
        foreach (var id in new[] { "tab", "item" })
        {
            Assert.That(client.EnqueueAction(new(GuaActionType.Select, id), out var receipt), Is.EqualTo(GuaActionError.None));
            Assert.That(receipt, Is.Positive);
            Assert.That(host.TryConsumeNextAction(out var request), Is.True);
            Assert.That((request.RequestId, request.NodeId, request.Action), Is.EqualTo((receipt, id, GuaActionType.Select)));
            host.EmitActionResult(request, true);
            Assert.That(client.TryPollActionEvent(receipt, out var done), Is.True);
            Assert.That((done.RequestId, done.NodeId, done.Succeeded), Is.EqualTo((receipt, id, true)));
        }
        foreach (var id in new[] { Folder, "list", "tabs" })
        {
            Assert.That(client.EnqueueAction(new(GuaActionType.Select, id), out var receipt), Is.EqualTo(GuaActionError.InvalidArgument));
            Assert.That(receipt, Is.Zero);
        }
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
    }

    [Test]
    public void OldHostRejectsOnlyExtendedRequests()
    {
        using var host = new GuaRuntime();
        host.BeginFrame("legacy");
        host.RegisterNode(new("ok", "button", "OK", default));
        host.EndFrame();
        using var client = Connect(host);
        Assert.That(client.GetVersion().Capabilities, Does.Not.Contain("semantic_ui_tree_v3"));
        Assert.Throws<NotSupportedException>(() => client.GetUiTreeV3Json());
        Assert.That(GuaAssertions.WaitForVisible(client, "ok", TimeSpan.Zero).Snapshot.SchemaVersion, Is.EqualTo(2));
        var failure = Assert.Throws<GuaActionException>(() => GuaAssertions.Query(client).ById("ok").Expand())!;
        Assert.That((failure.Kind, failure.Error, failure.RequestId), Is.EqualTo((GuaActionFailureKind.Rejected, GuaActionError.Unsupported, 0UL)));
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
        Assert.That(client.EnqueueAction(new(GuaActionType.Click, "ok"), out var id), Is.EqualTo(GuaActionError.None));
        Assert.That(host.TryConsumeAction(GuaActionType.Click, "ok", out var request), Is.True);
        host.EmitActionResult(request, true);
        Assert.That(client.TryPollActionEvent(id, out var done), Is.True);
        Assert.That((done.RequestId, done.Succeeded), Is.EqualTo((id, true)));
    }

    [Test]
    public async Task WebSocketLocatorsAndGuardedDispatchUseHostCompletion()
    {
        using var host = new GuaRuntime();
        host.EnableCompositeUi();
        void Frame(bool open)
        {
            host.BeginFrame("saves");
            Publish(host.RegisterNode, open);
            Assert.That(host.TryEndFrame(), Is.True);
        }
        Frame(false);
        using var client = Connect(host);
        Assert.That(client.GetVersion().Capabilities, Is.SupersetOf(new[] {
            "semantic_ui_tree_v3", "ui_tree_items_v1", "ui_popup_menu_v1", "ui_dialog_v1" }));
        using var old = JsonDocument.Parse(client.GetUiTreeJson());
        Assert.That(old.RootElement.GetProperty("schemaVersion").GetInt32(), Is.EqualTo(2));
        var folder = await GuaAssertions.WaitForStateAsync(client, Folder, node => node.Expanded == false, timeout: TimeSpan.Zero);
        Assert.That(folder.Snapshot.Role, Is.EqualTo("treeitem"));
        var dialog = await GuaAssertions.WaitForStateAsync(client, "dialog", node => node.Modal == true, timeout: TimeSpan.Zero);
        Assert.That(dialog.Snapshot.Modal, Is.True);
        var query = GuaAssertions.Query(client);
        Assert.That(client.EnqueueAction(new(GuaActionType.Expand, Folder, "toggle"), out var invalid),
            Is.EqualTo(GuaActionError.InvalidValue));
        Assert.That(invalid, Is.Zero);
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
        var pending = query.ByRole("treeitem", "Folder").WhereExpanded(false).ExpandAsync();
        Assert.That(pending.IsCompleted, Is.False, pending.Exception?.ToString());
        Assert.That(host.TryConsumeNextAction(out var request), Is.True);
        Assert.That((request.Action, request.NodeId), Is.EqualTo((GuaActionType.Expand, Folder)));
        Frame(true);
        host.EmitActionResult(request, true);
        var done = await pending;
        Assert.That((done.RequestId, done.NodeId, done.Succeeded), Is.EqualTo((request.RequestId, Folder, true)));
        var select = query.Within(Folder).ByRole("treeitem", "Save 7").SelectAsync();
        Assert.That(host.TryConsumeNextAction(out var selection), Is.True, select.Exception?.ToString());
        Assert.That((selection.Action, selection.NodeId, selection.Value), Is.EqualTo((GuaActionType.Select, Slot, Slot)));
        host.EmitActionResult(selection, true);
        Assert.That((await select).RequestId, Is.EqualTo(selection.RequestId));

        using var session = client.CreateGuardedDispatchSession();
        using var observation = JsonDocument.Parse(client.GetObserveSnapshotJson());
        var data = observation.RootElement.GetProperty("document");
        var guard = new GuaDispatchGuard(data.GetProperty("sessionEpoch").GetUInt64(), GuaObservationProfile.Debug,
            data.GetProperty("uiRevision").GetUInt64(), data.GetProperty("sourceId").GetString()!);
        var rejected = session.SendUi(guard, new(GuaActionType.Collapse, Folder, DeltaY: 1));
        Assert.That((rejected.State, rejected.Error), Is.EqualTo((GuaRemoteDispatchState.Rejected, "invalid_value")));
        Assert.That(rejected.RequestId, Is.Null);
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
        var attempt = session.SendUi(guard, new(GuaActionType.Collapse, Folder));
        Assert.That(attempt.State, Is.EqualTo(GuaRemoteDispatchState.Enqueued));
        Assert.That(host.TryConsumeNextAction(out var folded), Is.True);
        Assert.That((folded.RequestId, folded.Action), Is.EqualTo((attempt.RequestId!.Value, GuaActionType.Collapse)));
        host.EmitActionResult(folded, true);
        Assert.That(session.Poll(attempt).State, Is.EqualTo(GuaRemoteDispatchState.Completed));
        Assert.That(attempt.Completion!.Value.GetProperty("succeeded").GetBoolean(), Is.True);
        Assert.That(host.TryConsumeNextAction(out _), Is.False);
    }
}
