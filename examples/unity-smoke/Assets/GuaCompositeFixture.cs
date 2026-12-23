using System;
using System.Collections;
using System.Collections.Generic;
using System.Linq;
using Gua.Core;
using Gua.Unity;
using UnityEngine;
using UnityEngine.UI;
using UnityEngine.UIElements;
using UButton = UnityEngine.UI.Button;
using VButton = UnityEngine.UIElements.Button;

// GUA_COMPOSITE_UI=toolkit|ugui. Both use actual runtime buttons and the
// same save model. Only the uGUI tree needs a custom semantic provider.
public static partial class GuaUnityFixture
{
    private sealed class SaveFixture
    {
        private readonly bool toolkit;
        private readonly object root;
        private readonly HashSet<int> saves = new() { 7, 8 };
        private readonly Dictionary<int, UButton> rows = new();
        private readonly List<int> order = new();
        private readonly HashSet<int> expanded = new();
        private int selected = -1, offset;
        private int folds, selections, pins, commands, cancelled, confirmed, topClicks, disabled, replaced;
        private bool reversed, pinned, duplicateRejected, standardRejected, adapterRejected;
        private object result, counters, menu, submenu, dialog, details;
        private object menuSession, dialogSession;
        private IDisposable menuRegistration, dialogRegistration;
        private Func<GuaUiNode> describeMenu, describeDialog;
        private TreeView tree;

        internal SaveFixture(Canvas canvas, bool toolkit)
        {
            this.toolkit = toolkit;
            if (toolkit)
            {
                var document = new GameObject("Saves UI", typeof(UIDocument)).GetComponent<UIDocument>();
                document.panelSettings = Resources.Load<PanelSettings>("GuaFixturePanelSettings");
                root = document.rootVisualElement;
            }
            else
            {
                canvas.GetComponent<CanvasScaler>().referenceResolution = new Vector2(640, 360);
                root = canvas.transform;
            }

            result = Make("Result", root, "Ready", 222, 44, 200);
            counters = Make("Events", root, "", 6, 305, 628);
            if (toolkit) BuildTree();
            else BuildCustomTree();
            var trigger = Make("Actions", root, "Actions", 222, 10, 94, () =>
            {
                menuSession = new object();
                Show(submenu, false);
                Show(menu, true);
            });
            Make("Reorder", root, "Reorder", 320, 10, 94, () =>
            {
                reversed = !reversed;
                if (toolkit) RebuildTree();
                else LayoutRows();
            });
            if (toolkit)
            {
                var input = new TextField("Filter") { name = "Filter", delegatesFocus = false, focusable = true };
                Position(input, 420, 10, 205, 24);
                ((VisualElement)root).Add(input);
                var keys = (Label)Make("Keys", root, "button keys=0", 420, 44, 200);
                ((VButton)trigger).RegisterCallback<KeyDownEvent>(_ => keys.text = "button keys=1");
                Make("Queue", root, "Queue keys", 420, 75, 105, () =>
                {
                    // Keep the original input focused while the client queues
                    // two commands for the same frame.
                    input.Focus();
                    var adapter = Resources.FindObjectsOfTypeAll<GuaUnityRuntime>().Single(instance => instance.isActiveAndEnabled);
                    adapter.enabled = false;
                    adapter.StartCoroutine(Resume(adapter));
                });
            }
            BuildMenu();
            BuildDialogs();
            try { Register(trigger is UButton b ? b.transform : trigger, "standard", describeMenu).Dispose(); }
            catch (InvalidOperationException) { standardRejected = true; }
            try { Register(menu, "duplicate", describeMenu).Dispose(); }
            catch (InvalidOperationException) { duplicateRejected = true; }
            // An existing IGuaUnityControlAdapter can own a Transform without
            // a built-in Selectable. Providers cannot displace its policy.
            var legacy = new GameObject("Legacy owner", typeof(RectTransform), typeof(GuaUnityThrowingControl));
            try { Register(legacy.transform, "legacy", describeMenu).Dispose(); }
            catch (InvalidOperationException) { adapterRejected = true; }
            finally { UnityEngine.Object.Destroy(legacy); }
            Status();
        }

        private static string LabelFor(int key) => key switch
        {
            42 => "Folder", 7 => "Save 7", 8 => "Save 8", 10 or 11 => "Archive",
            12 => "Secret", _ => "Backup " + (key - 20)
        };

        private IEnumerable<int> Children() => (reversed ? new[] { 8, 7 } : new[] { 7, 8 }).Where(saves.Contains);

        private void BuildTree()
        {
            tree = new TreeView { name = "Saves", fixedItemHeight = 26, selectionType = SelectionType.Single };
            Position(tree, 10, 10, 200, 218);
            tree.makeItem = () => new Label();
            tree.bindItem = (view, index) => ((Label)view).text = tree.GetItemDataForIndex<string>(index);
            ((VisualElement)root).Add(tree);
            RebuildTree();
            GuaUnityAdapterRegistry.SetTreeItemPolicy(tree, 12, new(Exposure: GuaAgentExposure.Private));
            tree.itemExpandedChanged += change => { if (change.id == 42) folds++; Status(); };
            tree.selectionChanged += _ => Select(tree.selectedIds.DefaultIfEmpty(-1).First());
        }

        private void RebuildTree()
        {
            var open = tree.viewController != null && tree.viewController.Exists(42) && tree.IsExpanded(42);
            TreeViewItemData<string> Row(int key) => new(key, LabelFor(key));
            var items = new List<TreeViewItemData<string>> { new(42, "Folder", Children().Select(Row).ToList()) };
            items.AddRange(new[] { 10, 11, 12 }.Select(Row));
            items.AddRange(Enumerable.Range(20, 18).Select(Row));
            tree.SetRootItems(items);
            tree.Rebuild();
            if (open && !tree.IsExpanded(42)) tree.ExpandItem(42);
            if (saves.Contains(selected)) tree.SetSelectionByIdWithoutNotify(new[] { selected });
        }

        private void BuildCustomTree()
        {
            var panel = (RectTransform)Panel("Saves", root, 10, 10, 200, 218);
            foreach (int key in new[] { 42, 7, 8, 10, 11, 12 }.Concat(Enumerable.Range(20, 18)))
                rows[key] = (UButton)Make("row" + key, panel, LabelFor(key), 2, 0, 180, () => Select(key));
            LayoutRows();
            Register(panel, "saves", () =>
            {
                var model = GuaUiNode.Tree("Saves", request =>
                {
                    offset = Mathf.Clamp(offset + Mathf.RoundToInt(request.DeltaY / (request.ScrollUnit == 1 ? 1 : 26)), 0, order.Count - 8);
                    LayoutRows();
                });
                GuaUiNode Row(int key) => GuaUiNode.TreeItem(key.ToString(), LabelFor(key), rows[key], selected == key, rows[key].onClick.Invoke);
                var folder = GuaUiNode.TreeItem("folder/a~", "Folder", rows[42], selected == 42, rows[42].onClick.Invoke,
                    expanded.Contains(42), open =>
                    {
                        if (open) expanded.Add(42); else expanded.Remove(42);
                        folds++;
                        LayoutRows();
                        Status();
                    });
                foreach (int key in Children()) folder.Children.Add(Row(key));
                model.Children.Add(folder);
                foreach (int key in new[] { 10, 11, 12 }.Concat(Enumerable.Range(20, 18)))
                {
                    var row = Row(key);
                    if (key == 12) row.Policy = new(Exposure: GuaAgentExposure.Private);
                    model.Children.Add(row);
                }
                return model;
            });
        }

        private void LayoutRows()
        {
            order.Clear();
            order.Add(42);
            if (expanded.Contains(42)) order.AddRange(Children());
            order.AddRange(new[] { 10, 11, 12 }.Concat(Enumerable.Range(20, 18)));
            foreach (var pair in rows)
            {
                var index = order.IndexOf(pair.Key) - offset;
                pair.Value.gameObject.SetActive(index >= 0 && index < 8);
                ((RectTransform)pair.Value.transform).anchoredPosition = new Vector2(pair.Key is 7 or 8 ? 16 : 2, -26 * index);
            }
        }

        private void Select(int key)
        {
            selected = key;
            selections++;
            Status("Selected " + key);
        }

        private void BuildMenu()
        {
            menu = Panel("Commands", root, 222, 80, 326, 144);
            var pin = Make("Pin", menu, "Pin", 0, 0, 105, () =>
            {
                pins++;
                pinned = !pinned;
                Show(menu, false);
                Status();
            });
            var blocked = Make("Disabled", menu, "Disabled", 0, 32, 105, () => { disabled++; Status(); });
            if (blocked is VButton v) v.SetEnabled(false);
            else ((UButton)blocked).interactable = false;
            var hidden = Make("Internal", menu, "Private command", 110, 0, 160, () => { disabled++; Status(); });
            var more = Make("More", menu, "More", 0, 64, 105, () => Show(submenu, true));
            var rebind = Make("Rebind", menu, "Rebind", 0, 96, 105, () => Rebind(false));
            submenu = Panel("More options", menu, 110, 56, 132, 38);
            var delete = Make("Delete", submenu, "Delete", 0, 8, 105, () =>
            {
                commands++;
                Show(menu, false);
                dialogSession = new object();
                if (selected == 7) Show(dialog, true);
                Status();
            });
            describeMenu = () =>
            {
                var list = GuaUiNode.Menu("Commands");
                list.Instance = menuSession;
                list.Children.Add(GuaUiNode.MenuItem("101", "Pin", pin, pinned));
                list.Children.Add(GuaUiNode.MenuItem("117", "Disabled", blocked));
                var command = GuaUiNode.MenuItem("internal", "Private command", hidden);
                command.Policy = new(Exposure: GuaAgentExposure.Private);
                list.Children.Add(command);
                var parent = GuaUiNode.MenuItem("200", "More", more);
                var child = GuaUiNode.Menu("More options", submenu);
                child.Children.Add(GuaUiNode.MenuItem("301", "Delete", delete));
                parent.Children.Add(child);
                list.Children.Add(parent);
                list.Children.Add(GuaUiNode.MenuItem("rebind", "Rebind", rebind));
                return list;
            };
            menuRegistration = Register(menu, "Actions/menu", describeMenu);
            Show(menu, false);
            Show(submenu, false);
        }

        private void BuildDialogs()
        {
            dialog = Panel("Confirmation", root, 220, 82, 300, 156);
            var text = Make("Body", dialog, "Remove Save 7?", 0, 0, 240);
            var ok = Make("OK", dialog, "OK", 0, 34, 82, () =>
            {
                confirmed++;
                Show(dialog, false);
                if (selected == 7 && saves.Remove(7))
                {
                    selected = -1;
                    if (toolkit) RebuildTree();
                    else LayoutRows();
                    Status("Deleted 7");
                }
                else Status("Wrong save");
            });
            var cancel = Make("Cancel", dialog, "Cancel", 88, 34, 82, () =>
            {
                cancelled++;
                Show(dialog, false);
                Status(saves.Contains(7) ? "Kept 7" : "Missing 7");
            });
            var more = Make("Details", dialog, "Details", 176, 34, 82, () => Show(details, true));
            var rebind = Make("Rebind", dialog, "Rebind", 0, 68, 82, () => Rebind(true));
            var blocked = Make("Back", dialog, "Covered", 88, 68, 82, () => { disabled++; Status(); });
            var group = Make("Blocked", dialog, "Group", 176, 68, 82, () => { disabled++; Status(); });
            if (group is VButton visual) visual.SetEnabled(false);
            else ((UButton)group).gameObject.AddComponent<CanvasGroup>().interactable = false;
            var hidden = Make("Internal", dialog, "Private button", 0, 102, 158, () => { disabled++; Status(); });
            GuaUnityAdapterRegistry.SetAgentPolicy(hidden, new(Exposure: GuaAgentExposure.Private));
            var cover = Panel("Cover", dialog, 88, 68, 82, 24);
            if (cover is VisualElement blocker) blocker.style.backgroundColor = Color.gray;
            else ((Transform)cover).gameObject.AddComponent<UnityEngine.UI.Image>().color = Color.gray;
            describeDialog = () =>
            {
                var node = GuaUiNode.Dialog("Delete save?", true);
                node.Instance = dialogSession;
                node.Children.Add(GuaUiNode.Body("Remove Save 7?", text));
                node.Children.Add(GuaUiNode.Button("ok", "OK", ok));
                node.Children.Add(GuaUiNode.Button("cancel", "Cancel", cancel));
                node.Children.Add(GuaUiNode.Button("details", "Details", more));
                node.Children.Add(GuaUiNode.Button("rebind", "Rebind", rebind));
                node.Children.Add(GuaUiNode.Button("covered", "Covered", blocked));
                node.Children.Add(GuaUiNode.Button("group", "Group", group));
                node.Children.Add(GuaUiNode.Button("internal", "Private button", hidden));
                return node;
            };
            dialogRegistration = Register(dialog, "Confirmation", describeDialog);
            Show(dialog, false);
            details = Panel("Details", root, 224, 206, 220, 76);
            var info = Make("Body", details, "Selected save", 0, 0, 176);
            var close = Make("OK", details, "OK", 0, 32, 100, () => { topClicks++; Show(details, false); Status(); });
            Register(details, "Details", () =>
            {
                var node = GuaUiNode.Dialog("Details", true);
                node.Children.Add(GuaUiNode.Body("Selected save", info));
                node.Children.Add(GuaUiNode.Button("ok", "OK", close));
                return node;
            });
            Show(details, false);
        }

        // Leave the bridge live while a request targeting the previous
        // publication queues. Reattach the same controls under a new owner.
        private static IEnumerator Resume(GuaUnityRuntime adapter)
        {
            yield return new WaitForSecondsRealtime(1);
            adapter.enabled = true;
        }

        private void Rebind(bool confirmation)
        {
            var adapter = Resources.FindObjectsOfTypeAll<GuaUnityRuntime>().Single(instance => instance.isActiveAndEnabled);
            adapter.enabled = false;
            adapter.StartCoroutine(Replace(adapter, confirmation));
        }

        private IEnumerator Replace(GuaUnityRuntime adapter, bool confirmation)
        {
            yield return new WaitForSecondsRealtime(1);
            if (confirmation)
            {
                dialogRegistration.Dispose();
                dialogRegistration = Register(dialog, "Confirmation", describeDialog);
            }
            else
            {
                // Destroy the actual controls and reuse their public IDs. The
                // queued Pin request belongs only to the detached instance.
                menuRegistration.Dispose();
                if (menu is VisualElement old) old.RemoveFromHierarchy();
                else UnityEngine.Object.Destroy(((Transform)menu).gameObject);
                menuSession = new object();
                BuildMenu();
                Show(menu, true);
            }
            replaced++;
            Status();
            adapter.enabled = true;
        }

        private void Status(string message = null)
        {
            static void Write(object control, string text)
            {
                if (control is Label label) label.text = text;
                else ((UnityEngine.UI.Text)control).text = text;
            }
            if (message != null) Write(result, message);
            Write(counters, $"fold={folds} select={selections} pin={pins} delete={commands} cancel={cancelled} ok={confirmed} top={topClicks} disabled={disabled} saves={saves.Count} rebound={replaced} duplicate={(duplicateRejected ? 1 : 0)} standard={(standardRejected ? 1 : 0)} adapter={(adapterRejected ? 1 : 0)}");
        }

        private static void Show(object panel, bool visible)
        {
            if (panel is VisualElement view) view.style.display = visible ? DisplayStyle.Flex : DisplayStyle.None;
            else ((Transform)panel).gameObject.SetActive(visible);
        }

        private static IDisposable Register(object owner, string id, Func<GuaUiNode> read) =>
            owner is VisualElement visual ? GuaUnityAdapterRegistry.RegisterProvider(visual, id, read) :
                GuaUnityAdapterRegistry.RegisterProvider((Transform)owner, id, read);

        private static void Position(VisualElement view, int x, int y, int w, int h)
        {
            view.style.position = UnityEngine.UIElements.Position.Absolute;
            view.style.left = x;
            view.style.top = y;
            view.style.width = w;
            view.style.height = h;
        }

        private static object Panel(string name, object parent, int x, int y, int w, int h)
        {
            if (parent is VisualElement view)
            {
                var panel = new VisualElement { name = name };
                Position(panel, x, y, w, h);
                view.Add(panel);
                return panel;
            }
            var rect = Rect(name, (Transform)parent, Vector2.zero, new Vector2(w, h));
            rect.anchorMin = rect.anchorMax = rect.pivot = new Vector2(0, 1);
            rect.anchoredPosition = new Vector2(x, -y);
            return rect;
        }

        private static object Make(string name, object parent, string label, int x, int y, int w, Action click = null)
        {
            if (parent is VisualElement view)
            {
                VisualElement element = click == null ? new Label(label) : new VButton(click) { text = label };
                element.name = name;
                if (name == "Events") element.style.fontSize = 10;
                Position(element, x, y, w, 24);
                view.Add(element);
                return element;
            }
            var rect = (RectTransform)Panel(name, parent, x, y, w, 24);
            var text = Text("Caption", rect, label, Vector2.zero, new Vector2(w, 24), name == "Events" ? 10 : 14);
            Stretch(text.rectTransform);
            if (click == null) return text;
            rect.gameObject.AddComponent<UnityEngine.UI.Image>().color = ButtonNormal;
            var button = rect.gameObject.AddComponent<UButton>();
            button.onClick.AddListener(click.Invoke);
            return button;
        }
    }
}
