using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Gua.Core;
using UnityEngine;
using UnityEngine.EventSystems;
using UnityEngine.UI;
using UnityEngine.UIElements;
using Button = UnityEngine.UI.Button;
using VisualButton = UnityEngine.UIElements.Button;

namespace Gua.Unity
{
public sealed partial class GuaUnityRuntime : MonoBehaviour
{
    // Compare against the last successful publication, never an intermediate
    // collection. Reused visual rows are not model identities.
    private Dictionary<string, Target> published = new(StringComparer.Ordinal);
    private ulong nextLifetime;
    private Target frontModal;
    private readonly HashSet<object> providerControls = new();

    private void PublishUi()
    {
        try
        {
            CollectBindings();
            runtime.BeginFrame(CurrentScreen());
            foreach (var target in targets.Values) runtime.RegisterNode(target.Node);
            if (!runtime.TryEndFrame()) throw new InvalidOperationException("Invalid Unity UI hierarchy.");
            (targets, published) = (published, targets);
        }
        catch
        {
            // Never leave an ambiguous or unregistered provider routable.
            published.Clear();
            clickTargetIds.Clear();
            PruneClickObservers();
            runtime.BeginFrame(CurrentScreen());
            runtime.TryEndFrame();
            throw;
        }
    }

    private void CollectBindings()
    {
        targets.Clear();
        frontModal = null;
        clickTargetIds.Clear();
        providerControls.Clear();
        frameFocusTarget = ResolveFocusTarget();
        CollectUiToolkit();
        CollectUGui();
        if (frontModal != null)
            foreach (var target in targets.Values)
                if (!Within(target, frontModal)) target.Node = target.Node with { Enabled = false };
        PruneClickObservers();
    }

    private bool Within(Target target, Target root)
    {
        for (int depth = 0; depth <= targets.Count; depth++)
        {
            if (target == root) return true;
            if (target.Node.ParentId == null || !targets.TryGetValue(target.Node.ParentId, out target)) return false;
        }
        return false;
    }

    private static bool SameBinding(Target last, Target current)
    {
        if (last.Provider != current.Provider || last.Node.Role != current.Node.Role ||
            last.Node.ParentId != current.Node.ParentId || !ReferenceEquals(last.Instance, current.Instance)) return false;
        if (last.Tree != null || current.Tree != null)
            return ReferenceEquals(last.Tree, current.Tree) && last.ModelId == current.ModelId;
        if (current.Value is ListItemTarget row)
            return last.Value is ListItemTarget old && row.List == old.List && row.Index == old.Index;
        // A legacy Transform adapter can allocate a new, short-lived
        // wrapper on every TryDescribe. The Transform owns that binding.
        // Still compare actual Unity components by instance on replacement.
        if (current.PolicyHost != null && current.Value is not UnityEngine.Object)
            return ReferenceEquals(last.PolicyHost, current.PolicyHost) && last.Value?.GetType() == current.Value?.GetType();
        return ReferenceEquals(last.Value, current.Value);
    }

    private bool Bind(GuaNodeDescriptor node, Target target)
    {
        if (targets.TryGetValue(node.Id, out var duplicate))
        {
            if (duplicate.Provider != null || target.Provider != null || duplicate.Tree != null || target.Tree != null ||
                node.Role == "tree" || duplicate.Node.Role == "tree")
                throw new InvalidOperationException("Duplicate composite UI ID.");
            runtime.AddLog(3, $"Duplicate Unity Gua id ignored: {node.Id}");
            return false;
        }
        target.Node = node;
        var same = published.TryGetValue(node.Id, out var last) && SameBinding(last, target);
        // A rebuilt owner invalidates every retained child, even if a game kept
        // the same button instance in a newly opened overlay.
        if (same && node.ParentId != null && targets.TryGetValue(node.ParentId, out var parent))
            same = published.TryGetValue(node.ParentId, out var oldParent) && oldParent.Node.Lifetime == parent.Node.Lifetime;
        target.Node = node with { Lifetime = same ? last.Node.Lifetime : ++nextLifetime };
        targets.Add(node.Id, target);
        if (node.Visible && node.Modal == true && (frontModal == null || IsAbove(target, frontModal))) frontModal = target;
        return true;
    }

    // Collection follows sibling paint order. Different panels and canvases
    // can have explicit sorting orders; the actual hit test still has to pass.
    private static bool IsAbove(Target next, Target previous)
    {
        static float Order(object value)
        {
            if (value is VisualElement element) return PanelOrder(element);
            var canvas = TransformOf(value)?.GetComponentInParent<Canvas>();
            return canvas != null ? canvas.rootCanvas.sortingOrder : 0;
        }
        return Order(next.Value) >= Order(previous.Value);
    }

    private static string EscapeKey(string key)
    {
        if (string.IsNullOrEmpty(key) || key.Contains("\0")) throw new InvalidOperationException("Missing or invalid logical UI key.");
        return key.Replace("~", "~0").Replace("/", "~1");
    }

    private static bool Picked(VisualElement control)
    {
        var rect = control.worldBound;
        if (!(rect.width > 0 && rect.height > 0) || control.panel == null) return false;
        var picked = control.panel.Pick(rect.center);
        return picked != null && (picked == control || control.Contains(picked));
    }

    private void CollectTreeItems(TreeView tree, string owner, bool visible, bool enabled)
    {
        var controller = tree.viewController;
        if (controller == null) return;
        var selected = new HashSet<int>(tree.selectedIds);
        var scroll = tree.Q<ScrollView>();
        var pending = new Stack<(int key, string parent, bool shown)>();
        foreach (var key in controller.GetRootItemIds().Reverse()) pending.Push((key, owner, visible));
        while (pending.Count != 0)
        {
            var (key, parent, shown) = pending.Pop();
            var modelKey = key.ToString(CultureInfo.InvariantCulture);
            var id = FitNodeId(owner + "/item/" + EscapeKey(modelKey));
            var branch = controller.HasChildren(key);
            var open = branch && tree.IsExpanded(key);
            var index = shown ? controller.GetIndexForId(key) : -1;
            var row = index >= 0 && controller.GetIdForIndex(index) == key ? tree.GetRootElementForIndex(index) : null;
            var onScreen = row != null && IsVisualHierarchyVisible(row) && row.worldBound.width > 0 &&
                row.worldBound.height > 0 && scroll != null && scroll.contentViewport.worldBound.Contains(row.worldBound.center);
            var data = controller.GetItemForId(key);
            var label = row?.Q<Label>()?.text ?? data as string ?? modelKey;
            // Only stable model references can distinguish replacement from a
            // simple rebind. Value types are boxed again on every observation.
            var identity = data == null || data is string || data.GetType().IsValueType ? null : data;
            var policy = ProviderPolicy(tree, GuaUnityAdapterRegistry.TreePolicy(tree, key));
            if (row != null && IsPrivateVisualHierarchy(row)) policy = new(Exposure: GuaAgentExposure.Private);
            var active = enabled && (!onScreen || (row.enabledInHierarchy && Picked(row)));
            var descriptor = new GuaNodeDescriptor(id, "treeitem", label, onScreen ? VisualBounds(row) : default,
                onScreen, active, parent, Selected: selected.Contains(key), AgentPolicy: policy)
            {
                BoundsUnknown = !onScreen, Expanded = branch ? open : null,
                Actions = tree.selectionType == SelectionType.Single ? null :
                    branch ? new[] { GuaActionType.Expand, GuaActionType.Collapse } : Array.Empty<GuaActionType>()
            };
            Bind(descriptor, new Target(tree) { Tree = tree, ModelId = key, Instance = identity });
            if (branch)
                foreach (var child in controller.GetChildrenIds(key).Reverse()) pending.Push((child, id, shown && open));
        }
    }

    private static GuaActionError ApplyTreeItem(Target target, GuaActionType action)
    {
        var tree = target.Tree;
        int key = target.ModelId;
        if (!tree.viewController.Exists(key)) return GuaActionError.NodeNotFound;
        if (action == GuaActionType.Select)
        {
            if (tree.selectionType != SelectionType.Single) return GuaActionError.Unsupported;
            tree.SetSelectionById(key);
            return GuaActionError.None;
        }
        if (action is not (GuaActionType.Expand or GuaActionType.Collapse) || !tree.viewController.HasChildren(key))
            return GuaActionError.Unsupported;
        bool open = action == GuaActionType.Expand;
        if (tree.IsExpanded(key) != open)
        {
            if (open) tree.ExpandItem(key);
            else tree.CollapseItem(key);
        }
        return tree.IsExpanded(key) == open ? GuaActionError.None : GuaActionError.Disabled;
    }

    private static float PanelOrder(VisualElement element)
    {
        foreach (var document in FindObjectsByType<UIDocument>(FindObjectsSortMode.None))
            if (document.rootVisualElement?.panel == element.panel && document.panelSettings != null)
                return document.panelSettings.sortingOrder;
        return 0;
    }

    private static Transform TransformOf(object value) => value switch
    {
        GameObject go when go != null => go.transform,
        Component component when component != null => component.transform,
        _ => null
    };

    private static bool CanvasState(Transform transform, out bool enabled)
    {
        enabled = true;
        if (transform == null || !transform.gameObject.activeInHierarchy) return false;
        var canvas = transform.GetComponentInParent<Canvas>();
        if (canvas == null || !canvas.isActiveAndEnabled) return false;
        for (var current = transform; current != null; current = current.parent)
        {
            bool stop = false;
            foreach (var group in current.GetComponents<CanvasGroup>())
            {
                if (!group.isActiveAndEnabled) continue;
                if (group.alpha <= 0f) return false;
                enabled &= group.interactable && group.blocksRaycasts;
                stop |= group.ignoreParentGroups;
            }
            if (stop) break;
        }
        return true;
    }

    private static bool RaycastHits(Transform transform)
    {
        if (EventSystem.current == null || transform is not RectTransform rect) return false;
        var canvas = rect.GetComponentInParent<Canvas>();
        if (canvas == null) return false;
        var camera = canvas.renderMode == RenderMode.ScreenSpaceOverlay ? null : canvas.worldCamera;
        var point = RectTransformUtility.WorldToScreenPoint(camera, rect.TransformPoint(rect.rect.center));
        var hits = new List<RaycastResult>();
        EventSystem.current.RaycastAll(new PointerEventData(EventSystem.current) { position = point }, hits);
        return hits.Count > 0 && hits[0].gameObject != null && hits[0].gameObject.transform.IsChildOf(rect);
    }

    private static GuaAgentPolicy ProviderPolicy(object target, GuaAgentPolicy declared)
    {
        var actual = GuaUnityAdapterRegistry.PolicyFor(target);
        bool hidden = target is VisualElement element && IsPrivateVisualHierarchy(element);
        for (var t = TransformOf(target); t != null; t = t.parent)
            hidden |= GuaUnityAdapterRegistry.PolicyFor(t)?.Exposure == GuaAgentExposure.Private ||
                GuaUnityAdapterRegistry.PolicyFor(t.gameObject)?.Exposure == GuaAgentExposure.Private;
        if (hidden || actual?.Exposure == GuaAgentExposure.Private || declared?.Exposure == GuaAgentExposure.Private)
            return new(Exposure: GuaAgentExposure.Private);
        if (declared == null) return actual;
        if (actual == null || ReferenceEquals(actual, declared)) return declared;
        // Combining independent field redactions for the same field is ambiguous.
        var rules = (actual.FieldRules ?? Array.Empty<GuaAgentFieldRule>())
            .Concat(declared.FieldRules ?? Array.Empty<GuaAgentFieldRule>()).ToArray();
        if (rules.GroupBy(r => r.Path).Any(g => g.Count() > 1)) return new(Exposure: GuaAgentExposure.Private);
        var allowed = actual.AllowedActions == null ? declared.AllowedActions :
            declared.AllowedActions == null ? actual.AllowedActions : actual.AllowedActions.Intersect(declared.AllowedActions).ToArray();
        return new(FieldRules: rules, AllowedActions: allowed);
    }

    internal static bool CanProvide(object root) => root switch
    {
        VisualElement element => VisualRole(element) == "panel",
        Transform transform => transform.GetComponent<Selectable>() == null &&
            transform.GetComponent<UnityEngine.UI.Text>() == null && transform.GetComponent<ScrollRect>() == null &&
            !GuaUnityAdapterRegistry.TryDescribe(transform, out _, out _, out _, out _),
        _ => false,
    };

    private void CollectProvider(GuaUnityAdapterRegistry.Registration entry, string parent, bool hostVisible)
    {
        if (!CanProvide(entry.Root)) throw new InvalidOperationException("Provider conflicts with a standard control.");
        var root = entry.Read() ?? throw new InvalidOperationException("A UI provider must return its root.");
        var seen = new HashSet<GuaUiNode>();
        void Walk(GuaUiNode node, string id, string parentId, bool visible, bool enabled)
        {
            if (node == null || !seen.Add(node)) throw new InvalidOperationException("A UI provider returned an invalid hierarchy.");
            var control = node.Control ?? entry.Root;
            if (control is UnityEngine.Object destroyed && destroyed == null) return;
            var transform = TransformOf(control);
            var visual = control as VisualElement;
            if (entry.Root is VisualElement owner)
            {
                if (visual == null || (visual != owner && !owner.Contains(visual))) return;
            }
            else if (transform == null || !transform.IsChildOf((Transform)entry.Root)) return;
            if (node.Control != null && !providerControls.Add(control))
                throw new InvalidOperationException("A physical control is registered more than once.");

            visible &= node.Visible;
            enabled &= node.Enabled;
            bool button = control is Button or VisualButton;
            var click = node.Role is "button" or "menuitem";
            bool row = node.Role == "treeitem";
            if (row && node.Expanded.HasValue && node.Children.Count == 0)
                throw new InvalidOperationException("A leaf row cannot expose an expansion state.");
            // A scrolled-out branch can have visible children. Its folding
            // state is inherited, but recycled row visibility is local.
            bool childrenShown = visible && (!row || node.Expanded == true);
            bool childrenEnabled = enabled;
            var bounds = default(GuaBounds);
            if (visual != null)
            {
                visible &= IsVisualHierarchyVisible(visual);
                enabled &= visual.enabledInHierarchy;
                if (visible && (click || row)) enabled &= Picked(visual);
                bounds = VisualBounds(visual);
            }
            else
            {
                visible &= CanvasState(transform, out var acceptsInput);
                enabled &= acceptsInput;
                if (control is Selectable selectable)
                {
                    visible &= selectable.IsActive();
                    enabled &= selectable.IsInteractable();
                }
                if (visible && (click || row)) enabled &= RaycastHits(transform);
                if (visible && transform is RectTransform rect) bounds = ScreenBounds(rect, transform.GetComponentInParent<Canvas>());
            }
            // The existing Button route owns activation, so it cannot also
            // invoke a provider click callback.
            if (button && click && node.Handlers.ContainsKey(GuaActionType.Click))
                throw new InvalidOperationException("A button already has a click handler.");
            var actions = node.Handlers.Keys.ToList();
            if (button && click) actions.Add(GuaActionType.Click);
            var sensitive = sensitiveTargetIds.Contains(id) || sensitiveTargets.TryGetValue(control, out _);
            var policy = ProviderPolicy(control, node.Policy);
            if (control != entry.Root) policy = ProviderPolicy(entry.Root, policy);
            var descriptor = new GuaNodeDescriptor(id, node.Role, sensitive ? id : node.Label, bounds,
                visible, enabled, parentId, sensitive ? null : node.Text, sensitive ? null : node.Value,
                Checked: node.Checked, Selected: node.Selected, AgentPolicy: policy)
            {
                Expanded = node.Expanded, Modal = node.Modal, Actions = actions,
                BoundsUnknown = !visible || (node != root && node.Control == null)
            };
            Bind(descriptor, new Target(control) { Logical = node, Provider = entry, Instance = node.Instance });
            if (button && click) ObserveClick(control, id);
            foreach (var child in node.Children)
            {
                var key = EscapeKey(child.Key);
                var path = child.Role == "treeitem" ? entry.Id + "/item/" + key :
                    child.Role == "menuitem" ? id + "/item/" + key : id + "/" + key;
                Walk(child, FitNodeId(path), id, row ? childrenShown : visible, row ? childrenEnabled : enabled);
            }
        }
        Walk(root, FitNodeId(entry.Id), parent, hostVisible, true);
    }

    private GuaActionError ValidateLive(Target target, GuaActionRequest request)
    {
        var node = target.Node;
        if (!published.TryGetValue(node.Id, out var original) || node.Lifetime != original.Node.Lifetime)
            return GuaActionError.NodeNotFound;
        if (request.ObservationProfile == GuaObservationProfile.Player)
        {
            // The core checked the published focus and its role preset. Do
            // not redirect an implicit key after a preceding handler moves it.
            if (request.Action == GuaActionType.PressKey && string.IsNullOrEmpty(request.NodeId) &&
                (original.Node.Focused != true || node.Focused != true))
                return GuaActionError.Unsupported;
            var parent = target;
            while (true)
            {
                if (!parent.Node.Visible || parent.Node.AgentPolicy?.Exposure == GuaAgentExposure.Private)
                    return GuaActionError.NodeNotFound;
                if (parent.Node.ParentId == null) break;
                if (!targets.TryGetValue(parent.Node.ParentId, out parent)) return GuaActionError.NodeNotFound;
            }
            if (node.AgentPolicy?.AllowedActions != null && !node.AgentPolicy.AllowedActions.Contains(request.Action))
                return GuaActionError.Unsupported;
            if (!IsAgentAuthorizedNow(target, request.Action)) return GuaActionError.NodeNotFound;
        }
        if (!node.Visible || !IsCurrentlyVisible(target.Value, node.Visible)) return GuaActionError.Hidden;
        if (!node.Enabled || !IsCurrentlyEnabled(target.Value, node.Enabled)) return GuaActionError.Disabled;
        if (node.Actions != null && !node.Actions.Contains(request.Action)) return GuaActionError.Unsupported;
        return GuaActionError.None;
    }

    private void DispatchActions()
    {
        while (this != null && enabled && runtime != null && runtime.TryConsumeNextAction(out var request))
        {
            var result = request;
            string value = null;
            Target target = null;
            var error = GuaActionError.NodeNotFound;
            bool suppress = false;
            try
            {
                // A preceding listener can close, rebind or cover the next
                // target in the same frame. Re-evaluate from the host model.
                CollectBindings();
                if (string.IsNullOrEmpty(request.NodeId) && request.Action == GuaActionType.PressKey)
                {
                    target = targets.Values.FirstOrDefault(t => t.Tree == null && IsFrameFocused(t.Value));
                    if (target == null) error = GuaActionError.Unsupported;
                }
                else if (request.NodeId != null) targets.TryGetValue(request.NodeId, out target);
                if (target != null && (error = ValidateLive(target, request)) == GuaActionError.None)
                {
                    suppress = request.Action == GuaActionType.Click && clickTargetIds.ContainsKey(target.Value);
                    if (suppress) suppressedClicks.Add(target.Value);
                    if (target.Tree != null) error = ApplyTreeItem(target, request.Action);
                    else if (target.Logical != null && target.Logical.Handlers.TryGetValue(request.Action, out var handler))
                    {
                        var satisfied = request.Action is GuaActionType.Expand or GuaActionType.Collapse &&
                            target.Node.Expanded == (request.Action == GuaActionType.Expand);
                        error = satisfied ? GuaActionError.None : handler(request);
                    }
                    else if (Apply(target.Value, request, out value, out var failure)) error = GuaActionError.None;
                    else error = failure;
                }
            }
            catch (Exception exception)
            {
                error = GuaActionError.InvalidValue;
                var redact = request.Sensitive || target?.Provider != null ||
                    IsSensitiveTarget(target?.Node.Id ?? request.NodeId, target?.Value);
                var detail = redact ? "[redacted]" : exception.Message;
                var message = $"Unity action {request.RequestId} ({request.Action}, node='{request.NodeId ?? "<null>"}') failed: {detail}";
                runtime.AddLog(3, message);
                Debug.LogError(message);
            }
            finally
            {
                if (target != null)
                {
                    if (suppress) suppressedClicks.Remove(target.Value);
                    if (request.Action == GuaActionType.SetValue && request.Sensitive)
                        MarkSensitive(target.Node.Id, target.Value);
                    result = ProtectSensitiveResult(request, target.Node.Id, target.Value);
                }
            }
            runtime?.EmitActionResult(result, error == GuaActionError.None, error, value);
        }
    }
}
}
