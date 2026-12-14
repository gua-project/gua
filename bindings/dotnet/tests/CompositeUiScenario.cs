using System.Text.Json;
using Gua.Core;
using Gua.Testing;
using NUnit.Framework;

namespace Gua.Integration;

// Intentionally shared by both test hosts. Every operation goes through a
// locator and an observed, request-correlated completion on the real bridge.
internal static class CompositeUiScenario
{
    private static readonly TimeSpan Limit = TimeSpan.FromSeconds(6);

    internal static void Run(IGuaContext context, bool player, bool unity)
    {
        var ids = new HashSet<ulong>();
        var query = GuaAssertions.Query(context);
        GuaLocatorQuery Role(string role, string label) => query.ByRole(role, label);
        GuaLocatorQuery Visible(string role, string label) => Role(role, label).WhereVisible().WaitForCount(1, Limit);
        void Done(GuaActionEvent e, GuaActionType action, string? expected = null)
        {
            Assert.That(e.RequestId, Is.Positive);
            Assert.That(ids.Add(e.RequestId), Is.True, $"Repeated completion {e.RequestId}");
            Assert.That((e.Succeeded, e.Action, e.Error), Is.EqualTo((true, action, GuaActionError.None)));
            if (expected != null) Assert.That(e.NodeId, Is.EqualTo(expected));
        }
        void Click(GuaLocatorQuery target) => Done(target.Click(Limit), GuaActionType.Click);
        void Counts(params string[] fields)
        {
            foreach (var field in fields)
                query.ByText(field, GuaMatchMode.Contains).WaitForCount(1, Limit);
        }
        void Reject(GuaLocatorQuery target)
        {
            var id = target.Get().Id;
            var error = context.EnqueueAction(new(GuaActionType.Click, id), out var requestId);
            Assert.That(error, Is.AnyOf(GuaActionError.Disabled, GuaActionError.Hidden, GuaActionError.NodeNotFound));
            Assert.That(requestId, Is.Zero);
        }
        void CheckPrivate(string id, string label)
        {
            query.ById(id).AssertCount(player ? 0 : 1);
            if (!player) return;
            Assert.That(context.GetUiTreeV3Json(), Does.Not.Contain(label));
            Assert.That(context.EnqueueAction(new(GuaActionType.Click, id), out var requestId),
                Is.EqualTo(GuaActionError.NodeNotFound));
            Assert.That(requestId, Is.Zero);
        }
        void Replace(GuaLocatorQuery scope, GuaLocatorQuery victim, int generation)
        {
            var id = victim.Get().Id;
            Click(scope);
            var failure = Assert.Throws<GuaActionException>(() =>
                GuaActionCompletion.EnqueueAndWait(context, new(GuaActionType.Click, id), Limit))!;
            Assert.That(failure.Kind, Is.EqualTo(GuaActionFailureKind.Failed));
            Assert.That(failure.RequestId, Is.Positive);
            Assert.That((failure.Error, failure.NodeId), Is.EqualTo((GuaActionError.NodeNotFound, id)));
            Assert.That(context.TryPollActionEvent(failure.RequestId, out _), Is.False);
            Counts($"rebound={generation}", "ok=0");
        }

        Assert.That(context.GetVersion().Capabilities, Does.Contain("semantic_ui_tree_v3"));
        var tree = Visible("tree", "Saves");
        using var v2 = JsonDocument.Parse(context.GetUiTreeJson());
        Assert.That(v2.RootElement.GetProperty("schemaVersion").GetInt32(), Is.EqualTo(2));
        Assert.That(context.GetUiTreeJson(), Does.Not.Contain("\"treeitem\"").And.Not.Contain("\"expanded\""));
        var root = tree.Get().Id;
        var folder = Role("treeitem", "Folder").Within(root, true);
        var parent = folder.WhereExpanded(false).Resolve(Limit).Id;
        var archive = Role("treeitem", "Archive").Within(root, true).QueryAll();
        Assert.That(archive, Has.Count.EqualTo(2));
        Assert.That(archive[0].Id, Is.Not.EqualTo(archive[1].Id));
        Role("treeitem", "Secret").AssertCount(player ? 0 : 1);
        if (player) Assert.That(context.GetUiTreeV3Json(), Does.Not.Contain("Secret"));
        var file = Role("treeitem", "Save 7").Within(parent, true);
        var other = Role("treeitem", "Save 8").Within(parent, true);
        file.WhereVisible().AssertCount(0);
        Done(folder.Expand(Limit), GuaActionType.Expand, parent);
        folder.WhereExpanded().WaitForCount(1, Limit);
        Done(folder.Expand(Limit), GuaActionType.Expand, parent);
        Counts("fold=1", "select=0");
        var row = file.WhereVisible().Resolve(Limit).Snapshot;
        Assert.That(row.Expanded, Is.Null);
        Assert.That(row.Actions, Does.Not.Contain("expand"));
        Done(file.Select(Limit), GuaActionType.Select, row.Id);
        file.WhereSelected().WaitForCount(1, Limit);
        query.ByText("Selected 7").WaitForCount(1, Limit);
        Counts("select=1");
        Click(Role("button", "Reorder"));
        Assert.That(file.WhereSelected().Resolve(Limit).Id, Is.EqualTo(row.Id));
        if (unity)
        {
            Done(tree.Scroll(0, 26, timeout: Limit), GuaActionType.Scroll, root);
            folder.WhereVisible().WaitForCount(0, Limit);
            if (player)
            {
                // Player requires a visible chain to the root. A scrolled-out
                // ancestor still hides its on-screen descendants in this profile.
                file.AssertCount(0);
                Assert.That(context.EnqueueAction(new(GuaActionType.Select, row.Id, row.Id), out var rejected),
                    Is.EqualTo(GuaActionError.NodeNotFound));
                Assert.That(rejected, Is.Zero);
            }
            else
                Assert.That(file.WhereVisible().WhereEnabled().Resolve(Limit).Id, Is.EqualTo(row.Id));
            Done(tree.Scroll(0, -26, timeout: Limit), GuaActionType.Scroll, root);
            folder.WhereVisible().WaitForCount(1, Limit);
        }
        Done(tree.Scroll(0, 550, timeout: Limit), GuaActionType.Scroll, root);
        file.WhereVisible().WaitForCount(0, Limit);
        if (!player)
            Assert.That(file.Get().Snapshot.KnownBounds, Is.EqualTo(GuaBoundsKnownState.None));
        Assert.That(context.EnqueueAction(new(GuaActionType.Select, row.Id, row.Id), out var hidden),
            Is.EqualTo(player ? GuaActionError.NodeNotFound : GuaActionError.Hidden));
        Assert.That(hidden, Is.Zero);
        Done(tree.Scroll(0, -550, timeout: Limit), GuaActionType.Scroll, root);
        file.WhereVisible().WaitForCount(1, Limit);
        Done(folder.Collapse(Limit), GuaActionType.Collapse, parent);
        file.WhereVisible().WaitForCount(0, Limit);
        Done(folder.Expand(Limit), GuaActionType.Expand, parent);
        Done(file.Select(Limit), GuaActionType.Select, row.Id);
        query.ByText("Selected 7").WaitForCount(1, Limit);

        var open = Role("button", "Actions");
        Click(open);
        var pin = Visible("menuitem", "Pin");
        var menuId = pin.Get().Snapshot.ParentId!;
        var menu = query.Within(menuId);
        var disabled = menu.ByRole("menuitem", "Disabled");
        disabled.Get().ToBeDisabled();
        Reject(disabled);
        pin.Get().ToBeChecked(false);
        if (unity)
        {
            Counts("duplicate=1", "standard=1", "adapter=1");
            CheckPrivate(menuId + "/item/internal", "Private command");
            Replace(menu.ByRole("menuitem", "Rebind"), pin, 1);
            Counts("pin=0");
        }
        Click(pin);
        pin.WaitForCount(0, Limit);
        Click(open);
        pin.WhereChecked().WaitForCount(1, Limit);
        Counts("pin=1", "disabled=0");

        var dialog = Role("dialog", "Delete save?").WhereVisible().WhereModal();
        string Delete()
        {
            var more = menu.ByRole("menuitem", "More");
            Click(more);
            var submenu = query.ByRole("menu").Within(more.Get().Id, true).WhereVisible().Resolve(Limit);
            Click(query.Within(submenu.Id, true).ByRole("menuitem", "Delete"));
            var id = dialog.Resolve(Limit).Id;
            query.Within(id).ByRole("text", "Remove Save 7?").WhereVisible().WaitForCount(1, Limit);
            return id;
        }
        var owner = Delete();
        var buttons = query.Within(owner, true);
        var ok = buttons.ByRole("button", "OK");
        if (unity)
        {
            CheckPrivate(owner + "/internal", "Private button");
            Reject(buttons.ByRole("button", "Covered"));
            Reject(buttons.ByRole("button", "Group"));
            Replace(buttons.ByRole("button", "Rebind"), ok, 2);
        }
        Click(buttons.ByRole("button", "Details"));
        var top = Visible("dialog", "Details").WhereModal().Resolve(Limit).Id;
        Reject(ok);
        Click(query.ByRole("button", "OK").Within(top, true));
        Role("dialog", "Details").WhereVisible().WaitForCount(0, Limit);
        Counts("top=1", "ok=0", "disabled=0");
        Click(buttons.ByRole("button", "Cancel"));
        dialog.WaitForCount(0, Limit);
        query.ByText("Kept 7").WaitForCount(1, Limit);
        file.WhereVisible().WaitForCount(1, Limit);
        other.WhereVisible().AssertCount(1);
        Counts("cancel=1", "ok=0", "delete=1", "saves=2");
        Click(open);
        Assert.That(Delete(), Is.EqualTo(owner));
        Click(ok);
        dialog.WaitForCount(0, Limit);
        query.ByText("Deleted 7").WaitForCount(1, Limit);
        file.AssertCount(0);
        other.WhereVisible().AssertCount(1);
        Counts("cancel=1", "ok=1", "delete=2", "disabled=0", "saves=1");
        Assert.That(context.TryPollActionEvent(out _), Is.False, "Uncorrelated or duplicate UI event.");
    }
}
