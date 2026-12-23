using System.Diagnostics;
using System.Text.Json;
using System.Text.RegularExpressions;
using Gua.Core;

namespace Gua.Testing;

public sealed partial record GuaLocatorQuery
{
    public GuaNodeExpectation Resolve(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ResolveAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public async Task<GuaNodeExpectation> ResolveAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default)
    {
        var budget = new LocatorBudget(timeout, pollInterval);
        var node = await WaitForMatchAsync(null, budget, cancellationToken).ConfigureAwait(false);
        return new GuaNodeExpectation(_context, node.Id, Describe(true), node.SchemaVersion == 3);
    }

    public GuaNodeExpectation WaitForActionable(GuaActionType action, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        WaitForActionableAsync(action, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public async Task<GuaNodeExpectation> WaitForActionableAsync(GuaActionType action, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default)
    {
        ActionName(action);
        var budget = new LocatorBudget(timeout, pollInterval);
        var node = await WaitForMatchAsync(action, budget, cancellationToken).ConfigureAwait(false);
        return new GuaNodeExpectation(_context, node.Id, Describe(true), node.SchemaVersion == 3);
    }

    public Task<GuaActionEvent> ClickAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Click), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Click(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ClickAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> FocusAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Focus), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Focus(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        FocusAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> SetValueAsync(string value, bool sensitive = false, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.SetValue, Value: value, Sensitive: sensitive), timeout, pollInterval, cancellationToken);

    public GuaActionEvent SetValue(string value, bool sensitive = false, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        SetValueAsync(value, sensitive, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> SetCheckedAsync(bool value, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.SetChecked, BoolValue: value), timeout, pollInterval, cancellationToken);

    public GuaActionEvent SetChecked(bool value, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        SetCheckedAsync(value, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> ExpandAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Expand), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Expand(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ExpandAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> CollapseAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Collapse), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Collapse(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        CollapseAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> SelectAsync(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Select), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Select(TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        SelectAsync(timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> SelectAsync(string value, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Select, Value: value), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Select(string value, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        SelectAsync(value, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> ScrollAsync(float deltaX, float deltaY, int unit = 0, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.Scroll, DeltaX: deltaX, DeltaY: deltaY, ScrollUnit: unit), timeout, pollInterval, cancellationToken);

    public GuaActionEvent Scroll(float deltaX, float deltaY, int unit = 0, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ScrollAsync(deltaX, deltaY, unit, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    public Task<GuaActionEvent> PressKeyAsync(string key, uint modifiers = 0, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        ActAsync(new(GuaActionType.PressKey, Key: key, Modifiers: modifiers), timeout, pollInterval, cancellationToken);

    public GuaActionEvent PressKey(string key, uint modifiers = 0, TimeSpan? timeout = null, TimeSpan? pollInterval = null, CancellationToken cancellationToken = default) =>
        PressKeyAsync(key, modifiers, timeout, pollInterval, cancellationToken).GetAwaiter().GetResult();

    private async Task<GuaActionEvent> ActAsync(GuaActionRequest request, TimeSpan? timeout, TimeSpan? pollInterval, CancellationToken cancellationToken)
    {
        var budget = new LocatorBudget(timeout, pollInterval);
        var trace = GuaTraceAction.Begin(_context, request, Describe(true));
        try
        {
            budget.Extended = request.Action == GuaActionType.Select && request.Value is null;
            var first = await WaitForMatchAsync(request.Action, budget, cancellationToken).ConfigureAwait(false);
            // Resolve again immediately before sending. Never retry once enqueue is attempted.
            var node = await WaitForMatchAsync(request.Action, budget, cancellationToken).ConfigureAwait(false);
            CheckBudget(budget, request.Action, "enqueue", cancellationToken);
            if ((budget.Extended || first.Role == "menuitem") && first.Id != node.Id)
                throw GuaActionCompletion.Create(_context, GuaActionFailureKind.Rejected, 0, request.Action, first.Id,
                    GuaActionError.NodeNotFound, "The resolved UI target changed before enqueue.", snapshotMetadata: budget.Metadata);
            if (request.Action == GuaActionType.Select && request.Value is null)
            {
                if (node.Role != "treeitem")
                    throw GuaActionCompletion.Create(_context, GuaActionFailureKind.Rejected, 0, request.Action, node.Id,
                        GuaActionError.InvalidValue, "Select without a value requires a treeitem.", snapshotMetadata: budget.Metadata);
                request = request with { Value = node.Id };
            }
            trace?.Resolved(node.Id, Describe(true));
            return await GuaActionCompletion.EnqueueWithBudgetAsync(_context, request with { NodeId = node.Id },
                budget.Limit, budget.Interval, budget.Clock, Describe(true), budget.LastState, cancellationToken, trace, node.SessionEpoch, budget.Channel).ConfigureAwait(false);
        }
        catch (GuaActionException error) when (error.RequestId == 0)
        {
            trace?.Failure(error);
            trace?.End(error.Kind == GuaActionFailureKind.Cancelled ? GuaTraceOutcome.Interrupted : GuaTraceOutcome.Failed,
                "before-send-" + error.Kind.ToString().ToLowerInvariant());
            throw;
        }
        catch (OperationCanceledException) { trace?.End(GuaTraceOutcome.Interrupted, "actionability-cancelled"); throw; }
        catch { trace?.End(GuaTraceOutcome.Unknown, "actionability-or-operation-failed"); throw; }
    }

    private async Task<GuaNodeSnapshot> WaitForMatchAsync(GuaActionType? action, LocatorBudget budget, CancellationToken cancellationToken)
    {
        var phase = action.HasValue ? "actionability" : "resolve";
        GuaTestingNative.RequireV1();
        if (_context is GuaWebSocketContext bridge) budget.Channel ??= new(bridge);
        budget.Extended |= Extended || action is GuaActionType.Expand or GuaActionType.Collapse;
        var filter = new Dictionary<string, object>();
        if (Expanded.HasValue) filter["expanded"] = Expanded.Value;
        if (Modal.HasValue) filter["modal"] = Modal.Value;
        if (action.HasValue) filter["action"] = (int)action.Value;
        if (_action != null) filter["byAction"] = _action;
        if (_checked.HasValue) filter["checked"] = _checked.Value;
        if (_selected.HasValue) filter["selected"] = _selected.Value;
        if (_focused.HasValue) filter["focused"] = _focused.Value;
        if (_value is not null && _valueMatch != GuaMatchMode.Regex)
        {
            filter["value"] = _value;
            filter["contains"] = _valueMatch == GuaMatchMode.Contains;
        }
        var options = JsonSerializer.Serialize(filter);
        if (_value is not null && _valueMatch == GuaMatchMode.Regex)
        {
            try { _ = new Regex(_value, RegexOptions.CultureInvariant, TimeSpan.FromMilliseconds(1)); }
            catch (ArgumentException)
            {
                GuaAssertions.Fail(_context, $"Invalid Gua value regex: selector={Describe(true)}, phase={phase}. {budget.Metadata}");
            }
        }
        while (true)
        {
            CheckBudget(budget, action, phase, cancellationToken);
            GuaQueryResult result;
            GuaNodeSnapshot? node = null;
            bool ready;
            try
            {
                // Require strict query support. Never fall back to a legacy first-match lookup.
                if (budget.Extended && budget.Channel != null && !budget.Negotiated)
                {
                    budget.Channel.RequireExtendedTree(budget.Remaining, cancellationToken,
                        Modal.HasValue ? "ui_dialog_v1" : "ui_tree_items_v1");
                    budget.Negotiated = true;
                    CheckBudget(budget, action, phase, cancellationToken);
                }
                string Tree() => budget.Channel is not null
                    ? budget.Channel.Tree(budget.Remaining, cancellationToken, budget.Extended)
                    : budget.Extended ? _context.GetUiTreeV3Json() : _context.GetUiTreeJson();
                var before = Tree();
                ObserveMetadata(before, budget, action, phase);
                CheckBudget(budget, action, phase, cancellationToken);
                result = budget.Channel is null ? _context.Query(_selector) :
                    budget.Channel.Query(_selector, budget.Remaining, cancellationToken);
                CheckBudget(budget, action, phase, cancellationToken);
                if (!result.Valid)
                    GuaAssertions.Fail(_context, $"Invalid Gua selector {Describe(true)}; phase={phase}.");
                // Filter every candidate and inspect actionability from one published snapshot.
                if (!budget.Extended && result.Matches.Any(m => m.Role is "tree" or "treeitem"))
                {
                    // A lookup by ID or text can discover a tree after the first v2 read.
                    budget.Extended = true;
                    continue;
                }
                var tree = Tree();
                ObserveMetadata(tree, budget, action, phase);
                CheckBudget(budget, action, phase, cancellationToken);
                // .NET value regexes retain their bounded runtime and syntax.
                var matches = result.Matches;
                if (_value is not null && _valueMatch == GuaMatchMode.Regex)
                {
                    var filtered = new List<GuaNodeQueryMatch>();
                    foreach (var match in matches)
                    {
                        CheckBudget(budget, action, phase, cancellationToken);
                        var candidate = GuaAssertions.TryGetSnapshot(_context, match.Id, tree);
                        var limit = TimeSpan.FromMilliseconds(Math.Max(1, Math.Min(int.MaxValue - 1, budget.Remaining.TotalMilliseconds)));
                        if (candidate is not null && Matches(candidate.Value, _value, _valueMatch, limit))
                            filtered.Add(match);
                    }
                    matches = filtered;
                }
                var query = JsonSerializer.Serialize(new { valid = true, matches = matches.Select(m => new { id = m.Id }) });
                using var decision = GuaTestingNative.gua_testing_resolve_v1(before, query, tree, options);
                if (decision.Status is not (GuaTestingNative.Ok or GuaTestingNative.Pending or GuaTestingNative.Ambiguous))
                    throw new InvalidDataException("Invalid Gua locator observation.");
                using var document = JsonDocument.Parse(decision.Json());
                CheckBudget(budget, action, phase, cancellationToken);
                var root = document.RootElement;
                if (!root.GetProperty("stable").GetBoolean())
                {
                    budget.LastState = "snapshot changed during selector query";
                    await DelayAsync(budget.Remaining < budget.Interval ? budget.Remaining : budget.Interval,
                        budget, action, phase, cancellationToken).ConfigureAwait(false);
                    continue;
                }
                var ids = new HashSet<string>(root.GetProperty("ids").EnumerateArray().Select(id => id.GetString()!), StringComparer.Ordinal);
                result = result with { Matches = matches.Where(m => ids.Contains(m.Id)).ToArray() };
                ready = decision.Status == GuaTestingNative.Ok;
                if (result.Matches.Count == 1)
                    node = GuaAssertions.TryGetSnapshot(_context, result.Matches[0].Id, tree);
            }
            catch (NotSupportedException) when (budget.Extended && action.HasValue)
            {
                throw GuaActionCompletion.Create(_context, GuaActionFailureKind.Rejected, 0, action.Value, null,
                    GuaActionError.Unsupported, "The host does not support UI Tree v3.", snapshotMetadata: budget.Metadata);
            }
            catch (OperationCanceledException) when (budget.Channel is not null)
            {
                CheckBudget(budget, action, phase, cancellationToken, expired: true);
                throw;
            }
            catch (RegexMatchTimeoutException)
            {
                var message = $"Gua locator regex evaluation timed out: selector={Describe(true)}, phase={phase}. {budget.Metadata}";
                if (action.HasValue)
                    throw GuaActionCompletion.Create(_context, GuaActionFailureKind.TimedOut, 0, action.Value, null, GuaActionError.None, message, snapshotMetadata: "");
                GuaAssertions.Fail(_context, message);
                throw new InvalidOperationException("Gua assertion failure handler returned unexpectedly.");
            }
            catch (ArgumentException) when (_value is not null && _valueMatch == GuaMatchMode.Regex)
            {
                // Regex exceptions contain both pattern and input. Do not retain them as an inner exception.
                GuaAssertions.Fail(_context, $"Invalid Gua value regex: selector={Describe(true)}, phase={phase}. {budget.Metadata}");
                throw new InvalidOperationException("Gua assertion failure handler returned unexpectedly.");
            }
            budget.LastState = $"count={result.Matches.Count}";
            if (result.Matches.Count > 1)
            {
                var candidates = string.Join("; ", result.Matches.Take(12).Select(match =>
                    $"{match.Id} ({match.Role}, label='<redacted>', parentId='{match.ParentId ?? "<root>"}')"));
                GuaAssertions.Fail(_context, $"Strict Gua selector matched {result.Matches.Count} nodes: {Describe(true)}; phase={phase}. Candidates: {candidates}. Narrow the scope with Within(...) or add stable id/state filters. {budget.Metadata}");
            }
            if (result.Matches.Count == 1)
            {
                budget.LastState = node is null ? "node disappeared or locator predicates changed" :
                    $"nodeId='{node.Id}', visible={node.Visible}, enabled={node.Enabled}, actionPublished={(!action.HasValue || node.Actions.Contains(ActionName(action.Value), StringComparer.Ordinal))}, sessionEpoch={node.SessionEpoch}, frameSequence={node.FrameSequence}, revision={node.Revision}";
                CheckBudget(budget, action, phase, cancellationToken);
                if (node is not null && ready) return node;
            }
            CheckBudget(budget, action, phase, cancellationToken);
            var remaining = budget.Limit - budget.Clock.Elapsed;
            await DelayAsync(remaining < budget.Interval ? remaining : budget.Interval, budget, action, phase, cancellationToken).ConfigureAwait(false);
        }
    }

    private async Task DelayAsync(TimeSpan delay, LocatorBudget budget, GuaActionType? action, string phase, CancellationToken token)
    {
        try { await Task.Delay(delay > TimeSpan.Zero ? delay : TimeSpan.Zero, token).ConfigureAwait(false); }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { CheckBudget(budget, action, phase, token); throw; }
    }

    private void CheckBudget(LocatorBudget budget, GuaActionType? action, string phase, CancellationToken token, bool expired = false)
    {
        if (!expired && !token.IsCancellationRequested && budget.Clock.Elapsed < budget.Limit) return;
        var message = $"Gua locator {(token.IsCancellationRequested ? "cancelled" : "timed out")}: selector={Describe(true)}, phase={phase}, last state: {budget.LastState}. {budget.Metadata}";
        if (action.HasValue)
            throw GuaActionCompletion.Create(_context, token.IsCancellationRequested ? GuaActionFailureKind.Cancelled : GuaActionFailureKind.TimedOut,
                0, action.Value, null, GuaActionError.None, message, snapshotMetadata: "");
        if (token.IsCancellationRequested) throw new OperationCanceledException(message, token);
        GuaAssertions.Fail(_context, message);
    }

    private void ObserveMetadata(string tree, LocatorBudget budget, GuaActionType? action, string phase)
    {
        using var document = JsonDocument.Parse(tree);
        var root = document.RootElement;
        ulong? Number(string name) => root.TryGetProperty(name, out var value) && value.TryGetUInt64(out var number)
            ? number : null;
        string Display(string name) => Number(name)?.ToString(System.Globalization.CultureInfo.InvariantCulture) ?? "<unknown>";
        var epoch = Number("sessionEpoch");
        if ((budget.Channel is not null && epoch is null) || epoch == 0 ||
            (budget.Epoch.HasValue && epoch != budget.Epoch))
        {
            var message = $"Gua session changed or is invalid during phase={phase}. No action was enqueued.";
            if (action.HasValue)
                throw GuaActionCompletion.Create(_context, GuaActionFailureKind.Unconfirmed, 0, action.Value,
                    null, GuaActionError.None, message, snapshotMetadata: budget.Metadata);
            throw new InvalidDataException(message);
        }
        budget.Epoch ??= epoch;
        budget.Metadata = $"sessionEpoch={Display("sessionEpoch")}, frameSequence={Display("frameSequence")}, revision={Display("revision")}.";
    }

    private static string ActionName(GuaActionType action) => action switch
    {
        GuaActionType.Click => "click",
        GuaActionType.Focus => "focus",
        GuaActionType.SetValue => "set_value",
        GuaActionType.SetChecked => "set_checked",
        GuaActionType.Select => "select",
        GuaActionType.Scroll => "scroll",
        GuaActionType.Expand => "expand",
        GuaActionType.Collapse => "collapse",
        GuaActionType.PressKey => "press_key",
        _ => throw new ArgumentOutOfRangeException(nameof(action)),
    };

    private sealed class LocatorBudget
    {
        internal bool Extended, Negotiated;
        internal LocatorBudget(TimeSpan? timeout, TimeSpan? pollInterval)
        {
            Limit = timeout ?? GuaActionCompletion.DefaultTimeout;
            Interval = pollInterval ?? GuaActionCompletion.DefaultPollInterval;
            if (Limit < TimeSpan.Zero) throw new ArgumentOutOfRangeException(nameof(timeout));
            if (Interval <= TimeSpan.Zero) throw new ArgumentOutOfRangeException(nameof(pollInterval));
        }
        internal GuaWebSocketContext.ActionChannel? Channel { get; set; }
        internal ulong? Epoch { get; set; }
        internal TimeSpan Remaining => Limit - Clock.Elapsed;
        internal TimeSpan Limit { get; }
        internal TimeSpan Interval { get; }
        internal Stopwatch Clock { get; } = Stopwatch.StartNew();
        internal string LastState { get; set; } = "not observed";
        internal string Metadata { get; set; } = "sessionEpoch=<unknown>, frameSequence=<unknown>, revision=<unknown>.";
    }
}
