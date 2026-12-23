using System.Security.Cryptography;
using System.Text;
using Gua.Core;
using Stride.UI.Panels;

namespace Gua.Stride;

/// <summary>A snapshot of a logical control. Keep Instance stable until its model or popup session changes.</summary>
public sealed record StrideUiNode(string Key, string Role, string Label, object Instance)
{
    public IReadOnlyList<StrideUiNode> Children { get; init; } = [];
    public GuaBounds? Bounds { get; init; }
    public bool Visible { get; init; } = true;
    public bool Enabled { get; init; } = true;
    public bool? Expanded { get; init; }
    public bool? Selected { get; init; }
    public bool? Checked { get; init; }
    public bool? Modal { get; init; }
    public GuaAgentPolicy? Policy { get; init; }
    public Action? Click { get; init; }
    public Action? Select { get; init; }
    public Action<bool>? SetExpanded { get; init; }
    public Func<GuaActionRequest, GuaActionError>? Scroll { get; init; }

    internal GuaActionType[] Actions()
    {
        List<GuaActionType> actions = [];
        if (Click != null) actions.Add(GuaActionType.Click);
        if (Select != null) actions.Add(GuaActionType.Select);
        if (Scroll != null) actions.Add(GuaActionType.Scroll);
        if (SetExpanded != null)
        {
            actions.Add(GuaActionType.Expand);
            actions.Add(GuaActionType.Collapse);
        }
        return actions.ToArray();
    }

    internal GuaActionError Apply(GuaActionRequest request)
    {
        switch (request.Action)
        {
            case GuaActionType.Click when Click != null: Click(); break;
            case GuaActionType.Select when Select != null: Select(); break;
            case GuaActionType.Scroll when Scroll != null: return Scroll(request);
            case GuaActionType.Expand or GuaActionType.Collapse when SetExpanded != null:
                var expand = request.Action == GuaActionType.Expand;
                if (Expanded != expand) SetExpanded(expand);
                break;
            default: return GuaActionError.Unsupported;
        }
        return GuaActionError.None;
    }
}

public sealed partial class StrideUiAdapter
{
    private sealed class Registration(StrideUiAdapter owner, Panel root, Func<StrideUiNode?> read) : IDisposable
    {
        public Func<StrideUiNode?> Read { get; } = read;

        public void Dispose()
        {
            owner.CheckThread();
            if (owner.providers.GetValueOrDefault(root) != this) return;
            owner.providers.Remove(root);
            owner.providerVersion++;
        }
    }

    private sealed record Binding(Registration Provider, object Instance, ulong Lifetime);
    private readonly Dictionary<Panel, Registration> providers = new(ReferenceEqualityComparer.Instance);
    private Dictionary<string, Binding> bindings = new(StringComparer.Ordinal);
    private Dictionary<string, Binding> nextBindings = new(StringComparer.Ordinal);
    private readonly Dictionary<string, StrideUiNode> logical = new(StringComparer.Ordinal);
    private readonly List<GuaNodeDescriptor> frame = [];
    private ulong generation;
    private ulong providerVersion;

    /// <summary>Replace descendants of a custom panel with its logical model. Return null when closed.</summary>
    public IDisposable RegisterComposite(Panel root, Func<StrideUiNode?> read)
    {
        CheckThread();
        ObjectDisposedException.ThrowIf(disposed, this);
        ArgumentNullException.ThrowIfNull(root);
        ArgumentNullException.ThrowIfNull(read);
        var registration = new Registration(this, root, read);
        if (!providers.TryAdd(root, registration))
            throw new InvalidOperationException("The panel already has a composite UI provider.");
        providerVersion++;
        return registration;
    }

    private static string ModelId(string owner, string key)
    {
        ArgumentException.ThrowIfNullOrEmpty(key);
        if (key.Contains('\0')) throw new ArgumentException("A model key cannot contain NUL.");
        var id = owner + "/" + key.Replace("~", "~0").Replace("/", "~1");
        if (Encoding.UTF8.GetByteCount(id) <= 127) return id;
        // A separate namespace keeps shortened IDs distinct from literal model keys.
        return "stride-hash-" + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(id)));
    }

    private void CollectModel(Registration provider, string owner, StrideUiNode item, GuaNodeDescriptor parent)
    {
        ArgumentNullException.ThrowIfNull(item.Instance);
        var valid = item.Role switch
        {
            "tree" => parent.Role == "panel",
            "treeitem" => parent.Role == "tree" || (parent.Role == "treeitem" && parent.Expanded.HasValue),
            "menu" => parent.Role is "panel" or "menuitem",
            "menuitem" => parent.Role == "menu",
            "dialog" => parent.Role is "panel" or "dialog",
            "text" or "button" => parent.Role == "dialog",
            _ => false
        };
        if (!valid || (item.Checked.HasValue && item.Role != "menuitem") ||
            (item.Selected.HasValue && item.Role != "treeitem") ||
            (item.Expanded.HasValue && item.Role != "treeitem") ||
            (item.Modal.HasValue && item.Role != "dialog") ||
            (item.Click != null && item.Role is not ("button" or "menuitem")) ||
            (item.Scroll != null && item.Role != "tree") ||
            (item.Select != null && item.Role != "treeitem") ||
            (item.SetExpanded != null && !item.Expanded.HasValue))
            throw new ArgumentException("Invalid composite node state or hierarchy.");
        var id = ModelId(owner, item.Key);
        if (!logical.TryAdd(id, item)) throw new ArgumentException("Duplicate composite model key.");
        var binding = bindings.TryGetValue(id, out var old) && old.Provider == provider &&
            ReferenceEquals(old.Instance, item.Instance) ? old : new Binding(provider, item.Instance, ++generation);
        nextBindings.Add(id, binding);
        var visible = parent.Visible && item.Visible && !(parent.Role == "treeitem" && parent.Expanded != true);
        var node = new GuaNodeDescriptor(id, item.Role, item.Label, item.Bounds ?? default,
            visible, parent.Enabled && item.Enabled, parent.Id, Text: item.Role == "text" ? item.Label : null,
            Checked: item.Checked, Selected: item.Selected, AgentPolicy: item.Policy)
        {
            Lifetime = binding.Lifetime, Expanded = item.Expanded, Modal = item.Modal,
            BoundsUnknown = item.Bounds == null, Actions = item.Actions()
        };
        frame.Add(node);
        foreach (var child in item.Children) CollectModel(provider, owner, child, node);
    }

    private bool PublishFrame()
    {
        // Parents precede children. Only the last visible modal and its descendants receive input.
        var front = frame.FindLastIndex(n => n.Visible && n.Modal == true);
        HashSet<string>? scope = front < 0 ? null : new(StringComparer.Ordinal) { frame[front].Id };
        foreach (var node in frame)
        {
            var published = node;
            if (scope != null)
            {
                if (node.ParentId != null && scope.Contains(node.ParentId)) scope.Add(node.Id);
                if (!scope.Contains(node.Id)) published = node with { Enabled = false };
            }
            if (!Runtime.TryRegisterNode(published))
            {
                Runtime.TryEndFrame();
                return false;
            }
        }
        return Runtime.TryEndFrame();
    }
}
