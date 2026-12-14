namespace Gua.Core;

public enum GuaAgentExposure { Auto = 0, Private = 1 }
public enum GuaAgentFieldMode { Keep = 0, Omit = 1, Redact = 2, Replace = 3, Quantize = 4 }
public sealed record GuaAgentFieldRule(string Path, GuaAgentFieldMode Mode, object? Replacement = null, double Quantum = 0);
public sealed record GuaAgentPolicy(
    GuaAgentExposure? Exposure = null,
    IReadOnlyList<GuaAgentFieldRule>? FieldRules = null,
    IReadOnlyList<GuaActionType>? AllowedActions = null);

[Flags]
public enum GuaNodeKnownState : ulong
{
    None = 0,
    ParentId = 1UL << 0,
    Text = 1UL << 1,
    Value = 1UL << 2,
    Focused = 1UL << 3,
    Hovered = 1UL << 4,
    Pressed = 1UL << 5,
    Checked = 1UL << 6,
    Selected = 1UL << 7,
    CaretPosition = 1UL << 8,
    Selection = 1UL << 9,
    Scroll = 1UL << 10,
    ScrollMax = 1UL << 11,
    RangeValue = 1UL << 12,
    RangeMin = 1UL << 13,
    RangeMax = 1UL << 14,
    SelectedIndex = 1UL << 15,
    Expanded = 1UL << 16,
    Modal = 1UL << 17,
}

public sealed record GuaNodeDescriptor(
    string Id,
    string Role,
    string Label,
    GuaBounds Bounds,
    bool Visible = true,
    bool Enabled = true,
    string? ParentId = null,
    string? Text = null,
    string? Value = null,
    bool? Focused = null,
    bool? Hovered = null,
    bool? Pressed = null,
    bool? Checked = null,
    bool? Selected = null,
    long? CaretPosition = null, long? SelectionStart = null, long? SelectionEnd = null,
    double? ScrollX = null, double? ScrollY = null, double? ScrollMaxX = null, double? ScrollMaxY = null,
    double? RangeValue = null, double? RangeMin = null, double? RangeMax = null, long? SelectedIndex = null,
    GuaAgentPolicy? AgentPolicy = null)
{
    /// <summary>Nonzero binding token, changed when a logical target is replaced. Opts into descriptor v5.</summary>
    public ulong Lifetime { get; init; }
    public bool? Expanded { get; init; }
    public bool? Modal { get; init; }
    public bool BoundsUnknown { get; init; }
    /// <summary>Optional subset of the role preset. An empty list makes the node observation-only.</summary>
    public IReadOnlyList<GuaActionType>? Actions { get; init; }

    internal GuaNodeKnownState GetKnownState()
    {
        if (Lifetime == 0 && (Expanded.HasValue || Modal.HasValue || BoundsUnknown || Actions != null))
            throw new ArgumentException("An extended UI node needs a nonzero lifetime.");
        var known = GuaNodeKnownState.None;
        if (ParentId is not null) known |= GuaNodeKnownState.ParentId;
        if (Text is not null) known |= GuaNodeKnownState.Text;
        if (Value is not null) known |= GuaNodeKnownState.Value;
        if (Focused.HasValue) known |= GuaNodeKnownState.Focused;
        if (Hovered.HasValue) known |= GuaNodeKnownState.Hovered;
        if (Pressed.HasValue) known |= GuaNodeKnownState.Pressed;
        if (Checked.HasValue) known |= GuaNodeKnownState.Checked;
        if (Selected.HasValue) known |= GuaNodeKnownState.Selected;
        if (CaretPosition.HasValue) known |= GuaNodeKnownState.CaretPosition;
        if (SelectionStart.HasValue && SelectionEnd.HasValue) known |= GuaNodeKnownState.Selection;
        if (ScrollX.HasValue && ScrollY.HasValue) known |= GuaNodeKnownState.Scroll;
        if (ScrollMaxX.HasValue && ScrollMaxY.HasValue) known |= GuaNodeKnownState.ScrollMax;
        if (RangeValue.HasValue) known |= GuaNodeKnownState.RangeValue;
        if (RangeMin.HasValue) known |= GuaNodeKnownState.RangeMin;
        if (RangeMax.HasValue) known |= GuaNodeKnownState.RangeMax;
        if (SelectedIndex.HasValue) known |= GuaNodeKnownState.SelectedIndex;
        if (Expanded.HasValue) known |= GuaNodeKnownState.Expanded;
        if (Modal.HasValue) known |= GuaNodeKnownState.Modal;
        return known;
    }

    internal static ulong ActionMask(IReadOnlyList<GuaActionType> actions, bool rejectDuplicates = true)
    {
        ulong mask = 0;
        foreach (var action in actions)
        {
            if (action < GuaActionType.Click || action > GuaActionType.Collapse)
                throw new ArgumentOutOfRangeException(nameof(actions));
            var bit = 1UL << (int)action;
            if (rejectDuplicates && (mask & bit) != 0)
                throw new ArgumentException("Duplicate UI action.", nameof(actions));
            mask |= bit;
        }
        return mask;
    }
}

public sealed record GuaNodeStateV2(
    GuaNodeKnownState KnownState,
    bool Visible,
    bool Enabled,
    string? ParentId,
    string? Text,
    string? Value,
    bool? Focused,
    bool? Hovered,
    bool? Pressed,
    bool? Checked,
    bool? Selected);
