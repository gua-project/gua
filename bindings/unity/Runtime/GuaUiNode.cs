using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using Gua.Core;
using UnityEngine;
using UnityEngine.UIElements;

namespace Gua.Unity
{
/// <summary>A semantic description supplied on each observation. No UI is created.</summary>
public sealed class GuaUiNode
{
    public string Key { get; }
    public string Role { get; }
    public string Label { get; }
    public object Control { get; }
    public bool Visible { get; set; } = true;
    public bool Enabled { get; set; } = true;
    public bool? Selected { get; set; }
    public bool? Expanded { get; set; }
    public bool? Checked { get; set; }
    public bool? Modal { get; set; }
    public string Text { get; set; }
    public string Value { get; set; }
    public GuaAgentPolicy Policy { get; set; }
    /// <summary>Stable reference for this binding. Change it on replacement or a new popup session.</summary>
    public object Instance { get; set; }
    public List<GuaUiNode> Children { get; } = new();
    internal readonly Dictionary<GuaActionType, Func<GuaActionRequest, GuaActionError>> Handlers = new();

    /// <summary>Advanced custom control. Attach only actions that the role supports.</summary>
    public GuaUiNode(string role, string key, string label, object control = null)
    {
        Role = role ?? throw new ArgumentNullException(nameof(role));
        Key = key;
        Label = label ?? "";
        Control = control;
    }

    public GuaUiNode On(GuaActionType action, Func<GuaActionRequest, GuaActionError> handler)
    {
        if (action < GuaActionType.Click || action > GuaActionType.Collapse)
            throw new ArgumentOutOfRangeException(nameof(action));
        Handlers.Add(action, handler ?? throw new ArgumentNullException(nameof(handler)));
        return this;
    }

    public static GuaUiNode Tree(string label, Action<GuaActionRequest> scroll = null)
    {
        var node = new GuaUiNode("tree", null, label);
        if (scroll != null) node.On(GuaActionType.Scroll, r => { scroll(r); return GuaActionError.None; });
        return node;
    }

    public static GuaUiNode TreeItem(string key, string label, object control, bool selected,
        Action select, bool? expanded = null, Action<bool> setExpanded = null)
    {
        var node = new GuaUiNode("treeitem", key, label, control) { Selected = selected, Expanded = expanded };
        if (select != null) node.On(GuaActionType.Select, _ => { select(); return GuaActionError.None; });
        if (setExpanded != null)
        {
            if (!expanded.HasValue) throw new ArgumentException("An expandable row needs an expansion state.");
            GuaActionError Set(bool state) { setExpanded(state); return GuaActionError.None; }
            node.On(GuaActionType.Expand, _ => Set(true)).On(GuaActionType.Collapse, _ => Set(false));
        }
        return node;
    }

    public static GuaUiNode Menu(string label, object control = null) => new("menu", "menu", label, control);
    public static GuaUiNode MenuItem(string key, string label, object control, bool? check = null) =>
        new("menuitem", key, label, control) { Checked = check };
    public static GuaUiNode Dialog(string title, bool? modal = null) => new("dialog", null, title) { Modal = modal };
    public static GuaUiNode Body(string text, object control) => new("text", "body", text, control) { Text = text };
    public static GuaUiNode Button(string key, string label, object control) => new("button", key, label, control);
}

public static partial class GuaUnityAdapterRegistry
{
    internal sealed class Registration : IDisposable
    {
        internal readonly object Root;
        internal readonly string Id;
        internal readonly Func<GuaUiNode> Read;
        internal Registration(object root, string id, Func<GuaUiNode> read)
        { Root = root; Id = id; Read = read; }

        public void Dispose()
        {
            if (Providers.TryGetValue(Root, out var entry) && ReferenceEquals(this, entry)) Providers.Remove(Root);
        }
    }

    private static readonly ConditionalWeakTable<object, Registration> Providers = new();
    private static readonly ConditionalWeakTable<TreeView, Dictionary<int, GuaAgentPolicy>> TreePolicies = new();

    /// <summary>Register a single owner for a custom subtree on Unity's main thread.</summary>
    public static IDisposable RegisterProvider(Transform root, string id, Func<GuaUiNode> read) =>
        RegisterRoot(root != null ? root : null, id, read);
    public static IDisposable RegisterProvider(VisualElement root, string id, Func<GuaUiNode> read) =>
        RegisterRoot(root, id, read);

    private static IDisposable RegisterRoot(object root, string id, Func<GuaUiNode> read)
    {
        if (root == null) throw new ArgumentNullException(nameof(root));
        if (string.IsNullOrWhiteSpace(id) || id.Contains("\0")) throw new ArgumentException("Missing or invalid UI owner ID.", nameof(id));
        if (read == null) throw new ArgumentNullException(nameof(read));
        if (!GuaUnityRuntime.CanProvide(root))
            throw new InvalidOperationException("A provider needs a custom panel, not a standard control.");
        if (Overlaps(root)) throw new InvalidOperationException("UI subtree already has a provider.");
        var entry = new Registration(root, id, read);
        Providers.Add(root, entry);
        return entry;
    }

    private static bool Overlaps(object root)
    {
        if (root is Transform transform)
        {
            for (var cursor = transform; cursor != null; cursor = cursor.parent)
                if (Providers.TryGetValue(cursor, out _)) return true;
            foreach (var item in transform.GetComponentsInChildren<Transform>(true))
                if (Providers.TryGetValue(item, out _)) return true;
        }
        if (root is VisualElement visual)
        {
            for (var cursor = visual; cursor != null; cursor = cursor.hierarchy.parent)
                if (Providers.TryGetValue(cursor, out _)) return true;
            var stack = new Stack<VisualElement>();
            stack.Push(visual);
            while (stack.Count > 0)
            {
                var item = stack.Pop();
                if (Providers.TryGetValue(item, out _)) return true;
                for (int i = 0; i < item.hierarchy.childCount; i++) stack.Push(item.hierarchy[i]);
            }
        }
        return false;
    }

    internal static bool TryProvider(object target, out Registration entry) => Providers.TryGetValue(target, out entry);

    public static void SetTreeItemPolicy(TreeView tree, int modelId, GuaAgentPolicy policy)
    {
        var policies = TreePolicies.GetOrCreateValue(tree);
        if (policy == null) policies.Remove(modelId);
        else policies[modelId] = policy;
    }

    internal static GuaAgentPolicy TreePolicy(TreeView tree, int modelId) =>
        TreePolicies.TryGetValue(tree, out var policies) && policies.TryGetValue(modelId, out var policy) ? policy : null;
}
}
