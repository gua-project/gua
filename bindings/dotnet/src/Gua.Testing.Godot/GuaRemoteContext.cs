using System.Net.WebSockets;
using System.Text;
using System.Text.Json;
using Gua.Core;

namespace Gua.Testing.Godot;

public sealed partial class GuaRemoteContext : IGuaContext, IGuaClockContext, IGuaAsyncClockContext, IGuaWorldContext, IDisposable
{
    private static readonly TimeSpan MinimumClockPauseResponseTimeout = TimeSpan.FromSeconds(11);
    private readonly Uri _bridgeUri;
    private readonly TimeSpan _requestTimeout;
    private readonly SemaphoreSlim _requestGate = new(1, 1);
    private ClientWebSocket? _socket;
    private readonly List<GuaActionEvent> _bufferedActionEvents = new();
    private int _nextId = 1;
    private bool _disposed;

    public GuaRemoteContext(string bridgeUrl, TimeSpan requestTimeout)
    {
        _bridgeUri = new Uri(bridgeUrl);
        _requestTimeout = requestTimeout;
    }

    private readonly GuaNetworkBridgeEndpoint? _networkEndpoint;
    public GuaRemoteContext(GuaNetworkBridgeEndpoint endpoint, TimeSpan requestTimeout)
        : this(endpoint.Address.AbsoluteUri, requestTimeout) => _networkEndpoint = endpoint;

    public GuaNodeState GetNodeState(string id)
    {
        var node = GetUiTree().FindNodeById(id)
            ?? throw new InvalidOperationException($"Gua node not found: {id}");
        return new GuaNodeState(node.Visible, node.Enabled);
    }

    public GuaRemoteUiTree GetRemoteTreeV3() => JsonSerializer.Deserialize<GuaRemoteUiTree>(GetUiTreeV3Json(), JsonOptions)
        ?? throw new InvalidDataException("Missing Gua UI Tree v3.");

    public string GetUiTreeV3Json()
    {
        if (!GetVersion().Capabilities.Contains("semantic_ui_tree_v3", StringComparer.Ordinal))
            throw new NotSupportedException("The Gua host does not support semantic_ui_tree_v3.");
        var tree = RequestRawResult(new { type = "get_ui_tree_v3" });
        using var document = JsonDocument.Parse(tree);
        if (document.RootElement.GetProperty("schemaVersion").GetInt32() != 3)
            throw new InvalidDataException("Expected a Gua UI Tree v3 response.");
        return tree;
    }

    public string GetUiTreeJson()
    {
        return RequestRawResult(new { type = "get_ui_tree" });
    }

    public string GetDiagnosticsJson()
    {
        return RequestRawResult(new { type = "get_diagnostics" });
    }

    public GuaVersion GetVersion()
    {
        return GuaVersion.Parse(RequestRawResult(new { type = "get_version" }));
    }

    /// <summary>Open a dedicated input and game-time owner on this Godot runtime.</summary>
    public GuaRemoteGuardedSession CreateGuardedDispatchSession()
    {
        using var snapshot = JsonDocument.Parse(RequestRawResult(new { type = "get_observe_snapshot" }));
        var source = snapshot.RootElement.GetProperty("document").GetProperty("sourceId").GetString();
        if (string.IsNullOrEmpty(source)) throw new InvalidDataException("Missing Godot runtime source.");
        using var client = _networkEndpoint is null
            ? new GuaWebSocketContext(_bridgeUri.AbsoluteUri, _requestTimeout)
            : new GuaWebSocketContext(_networkEndpoint, _requestTimeout);
        return client.CreateGuardedDispatchSession(source);
    }

    public GuaClockStatus GetClockStatus() => ToClockStatus(Request<RemoteClockStatus>(new { type = "get_clock" }));

    public GuaClockResult InstallClock(TimeSpan? initialTime = null, TimeSpan? step = null)
    {
        Request<RemoteClockStatus>(ClockCommand("clock_install", "initialTimeMs", (initialTime ?? TimeSpan.Zero).TotalMilliseconds, step));
        return GuaClockResult.Ok;
    }

    public async Task<GuaClockResult> InstallClockAsync(TimeSpan? initialTime = null, TimeSpan? step = null, CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(ClockCommand("clock_install", "initialTimeMs", (initialTime ?? TimeSpan.Zero).TotalMilliseconds, step), cancellationToken).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }

    public GuaClockResult PauseClock()
    {
        Request<RemoteClockStatus>(new { type = "clock_pause" }, responseTimeout: ClockPauseResponseTimeout);
        return GuaClockResult.Ok;
    }

    public async Task<GuaClockResult> PauseClockAsync(CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(new { type = "clock_pause" }, cancellationToken, responseTimeout: ClockPauseResponseTimeout).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }

    public GuaClockResult RunClockFor(TimeSpan duration, TimeSpan? step = null)
    {
        var clock = Request<RemoteClockStatus>(ClockCommand("clock_run_for", "durationMs", duration.TotalMilliseconds, step));
        if (clock.CompletionSessionEpoch is not { } completionEpoch || clock.CompletionAfterFrameSequence is not { } completionFrame ||
            clock.OperationSequence is not { } operationSequence)
            throw new NotSupportedException("The connected runtime does not provide correlated clock completion.");
        var deadline = DateTime.UtcNow + _requestTimeout;
        while (DateTime.UtcNow < deadline)
        {
            var context = GetContextStatus();
            if (context.SessionEpoch != completionEpoch) throw new InvalidOperationException("stale_session");
            if (clock.CompletedOperationSequence >= operationSequence && context.FrameSequence > completionFrame) return GuaClockResult.Ok;
            Thread.Sleep(5);
            clock = Request<RemoteClockStatus>(new { type = "get_clock" });
        }
        throw new TimeoutException("Timed out waiting for Gua clock run_for host completion.");
    }

    public async Task<GuaClockResult> RunClockForAsync(TimeSpan duration, TimeSpan? step = null, CancellationToken cancellationToken = default)
    {
        var clock = await RequestAsync<RemoteClockStatus>(ClockCommand("clock_run_for", "durationMs", duration.TotalMilliseconds, step), cancellationToken).ConfigureAwait(false);
        if (clock.CompletionSessionEpoch is not { } completionEpoch || clock.CompletionAfterFrameSequence is not { } completionFrame ||
            clock.OperationSequence is not { } operationSequence)
            throw new NotSupportedException("The connected runtime does not provide correlated clock completion.");
        var deadline = DateTime.UtcNow + _requestTimeout;
        while (DateTime.UtcNow < deadline)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var status = await RequestAsync<ContextStatusResult>(new { type = "get_context_status" }, cancellationToken).ConfigureAwait(false);
            if (status.SessionEpoch != completionEpoch) throw new InvalidOperationException("stale_session");
            if (clock.CompletedOperationSequence >= operationSequence && status.FrameSequence > completionFrame) return GuaClockResult.Ok;
            await Task.Delay(5, cancellationToken).ConfigureAwait(false);
            clock = await RequestAsync<RemoteClockStatus>(new { type = "get_clock" }, cancellationToken).ConfigureAwait(false);
        }
        throw new TimeoutException("Timed out waiting for Gua clock run_for host completion.");
    }

    public GuaClockResult ResumeClock()
    {
        Request<RemoteClockStatus>(new { type = "clock_resume" });
        return GuaClockResult.Ok;
    }

    public async Task<GuaClockResult> ResumeClockAsync(CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(new { type = "clock_resume" }, cancellationToken).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }

    private static GuaClockStatus ToClockStatus(RemoteClockStatus value) => new(value.Installed,
        string.Equals(value.State, "paused", StringComparison.Ordinal), value.NowMs, value.DefaultStepMs, value.PendingMs, value.Generation);

    private static Dictionary<string, object> ClockCommand(string type, string valueName, double value, TimeSpan? step)
    {
        var command = new Dictionary<string, object> { ["type"] = type, [valueName] = value };
        if (step.HasValue) command["stepMs"] = step.Value.TotalMilliseconds;
        return command;
    }

    public Task<GuaVersion> GetVersionAsync(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        return Task.Run(GetVersion, cancellationToken);
    }

    public string GetScreenshotJson()
    {
        return RequestRawResult(new { type = "get_screenshot" });
    }

    public GuaScreenshot CaptureScreenshot(TimeSpan timeout, ulong? afterFrameSequence = null)
    {
        try
        {
            return GuaScreenshot.Parse(RequestRawResult(new
            {
                type = "capture_screenshot",
                afterFrameSequence,
                timeoutMs = Math.Max(1, (int)timeout.TotalMilliseconds),
            }, timeout + _requestTimeout));
        }
        catch (InvalidOperationException error) when (error.Message.Contains("headless", StringComparison.Ordinal))
        { throw new GuaScreenshotException(GuaScreenshotError.Headless, "Godot viewport capture is unavailable in headless mode.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("rendering_disabled", StringComparison.Ordinal))
        { throw new GuaScreenshotException(GuaScreenshotError.RenderingDisabled, "Godot viewport rendering is disabled.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("unsupported", StringComparison.Ordinal))
        { throw new GuaScreenshotException(GuaScreenshotError.Unsupported, "The connected adapter does not support viewport capture.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("timed out", StringComparison.Ordinal))
        { throw new GuaScreenshotException(GuaScreenshotError.Timeout, $"Godot viewport capture timed out after {timeout:g}.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("stale_session", StringComparison.Ordinal))
        { throw new GuaScreenshotException(GuaScreenshotError.StaleSession, "The screenshot request belongs to a stale Gua session epoch.", error); }
        catch (OperationCanceledException error)
        { throw new GuaScreenshotException(GuaScreenshotError.Timeout, $"Godot viewport capture timed out after {timeout:g}.", error); }
    }

    public GuaContextStatus GetContextStatus()
    {
        var status = Request<ContextStatusResult>(new { type = "get_context_status" });
        return new GuaContextStatus(
            status.SessionEpoch, status.FrameSequence, status.Revision, status.NodeCount,
            status.PendingRequestCount, status.InFlightRequestCount, status.UnconsumedEventCount,
            status.LogCount, status.HasScreenshot, ActionOrNull(status.FirstPendingAction),
            status.FirstPendingNodeId, ActionOrNull(status.FirstEventAction), status.FirstEventNodeId)
        { WorldFrameSequence = status.WorldFrameSequence, WorldRevision = status.WorldRevision, WorldObjectCount = status.WorldObjectCount };
    }

    public GuaResetReport Reset(GuaResetOptions? options = null)
    {
        options ??= new GuaResetOptions();
        var expectedEpoch = options.ExpectedSessionEpoch ?? GetContextStatus().SessionEpoch;
        var report = Request<ResetReportResult>(new
        {
            type = "reset_context",
            expectedSessionEpoch = expectedEpoch,
            flags = (uint)options.Targets,
            flagsVersion = 2,
            strict = options.Strict,
        });
        return new GuaResetReport(
            (GuaResetResult)report.Result, report.PreviousSessionEpoch, report.SessionEpoch,
            report.PendingRequestCount, report.InFlightRequestCount, report.UnconsumedEventCount,
            report.DiscardedNodeCount, report.DiscardedPendingRequestCount, report.DiscardedInFlightRequestCount,
            report.DiscardedEventCount, report.DiscardedLogCount, report.DiscardedScreenshot,
            ActionOrNull(report.FirstPendingAction), report.FirstPendingNodeId,
            ActionOrNull(report.FirstEventAction), report.FirstEventNodeId)
        { DiscardedWorldObjectCount = report.DiscardedWorldObjectCount };
    }

    private static GuaActionType? ActionOrNull(int action) => action == 0 ? null : (GuaActionType)action;

    public string FindNodeById(string id)
    {
        return GetUiTree().FindNodeById(id)?.Id
            ?? throw new InvalidOperationException($"Gua node not found by id: {id}");
    }

    public string FindNodeByRole(string role, string? name = null)
    {
        var node = (role is "tree" or "treeitem" ? GetRemoteTreeV3() : GetUiTree()).Nodes.FirstOrDefault(node =>
            string.Equals(node.Role, role, StringComparison.Ordinal) &&
            (name is null || string.Equals(node.Label, name, StringComparison.Ordinal)));
        if (node is null)
        {
            throw new InvalidOperationException(name is null
                ? $"Gua node not found by role: {role}"
                : $"Gua node not found by role and name: {role}, {name}");
        }

        return node.Id;
    }

    public string FindNodeByText(string text)
    {
        var node = GetUiTree().Nodes.FirstOrDefault(node => string.Equals(node.Label, text, StringComparison.Ordinal));
        if (node is null)
        {
            throw new InvalidOperationException($"Gua node not found by text: {text}");
        }

        return node.Id;
    }

    public GuaQueryResult Query(GuaSelector selector)
    {
        ArgumentNullException.ThrowIfNull(selector);
        return Request<GuaQueryResult>(new
        {
            type = "query_nodes",
            selectorId = selector.Id,
            idMatch = (int)selector.IdMatch,
            role = selector.Role,
            roleMatch = (int)selector.RoleMatch,
            name = selector.Name,
            nameMatch = (int)selector.NameMatch,
            text = selector.Text,
            textMatch = (int)selector.TextMatch,
            parentId = selector.ParentId,
            directChild = selector.DirectChild ? 1 : 0,
            visible = (int)selector.Visible,
            enabled = (int)selector.Enabled,
        });
    }

    public bool EnqueueClick(string id)
    {
        Request<object?>(new { type = "click_node", nodeId = id }, allowNullResult: true);
        return true;
    }

    public GuaActionError EnqueueAction(GuaActionRequest request, out ulong requestId)
    {
        var type = request.Action switch
        {
            GuaActionType.Click => "click_node",
            GuaActionType.Focus => "focus_node",
            GuaActionType.SetValue => "set_value",
            GuaActionType.SetChecked => "set_checked",
            GuaActionType.Select => "select",
            GuaActionType.Scroll => "scroll",
            GuaActionType.Expand => "expand", GuaActionType.Collapse => "collapse",
            GuaActionType.PressKey => "press_key",
            _ => throw new ArgumentOutOfRangeException(nameof(request)),
        };
        var command = new Dictionary<string, object?>
        {
            ["type"] = type,
            ["deltaX"] = request.DeltaX,
            ["deltaY"] = request.DeltaY,
            ["checked"] = request.BoolValue,
            ["modifiers"] = request.Modifiers,
            ["sensitive"] = request.Sensitive,
            ["scrollUnit"] = request.ScrollUnit,
        };
        if (request.Action is GuaActionType.Expand or GuaActionType.Collapse)
        {
            var features = GetVersion().Capabilities;
            if (!features.Contains("semantic_ui_tree_v3") || !features.Contains("ui_tree_items_v1"))
            {
                requestId = 0;
                return GuaActionError.Unsupported;
            }
            if (string.IsNullOrEmpty(request.NodeId) || !string.IsNullOrEmpty(request.Value) || !string.IsNullOrEmpty(request.Key) ||
                request is not { BoolValue: false, DeltaX: 0, DeltaY: 0, Modifiers: 0, ScrollUnit: 0, Sensitive: false })
            {
                requestId = 0;
                return GuaActionError.InvalidValue;
            }
            command = new() { ["type"] = type };
        }
        if (request.NodeId is not null) command["nodeId"] = request.NodeId;
        if (request.Action is not (GuaActionType.Expand or GuaActionType.Collapse))
        {
            if (request.Value is not null) command["value"] = request.Value;
            if (request.Key is not null) command["key"] = request.Key;
        }
        try
        {
            var result = Request<ActionRequestResult>(command);
            requestId = result.RequestId;
            return GuaActionError.None;
        }
        catch (InvalidOperationException error)
        {
            requestId = 0;
            if (error.Message.Contains("node_not_found", StringComparison.Ordinal)) return GuaActionError.NodeNotFound;
            if (error.Message.Contains("hidden", StringComparison.Ordinal)) return GuaActionError.Hidden;
            if (error.Message.Contains("disabled", StringComparison.Ordinal)) return GuaActionError.Disabled;
            if (error.Message.Contains("unsupported", StringComparison.Ordinal)) return GuaActionError.Unsupported;
            if (error.Message.Contains("invalid_value", StringComparison.Ordinal)) return GuaActionError.InvalidValue;
            return GuaActionError.InvalidArgument;
        }
    }

    public bool TryPollActionEvent(out GuaActionEvent e)
    {
        if (_bufferedActionEvents.Count != 0)
        {
            e = _bufferedActionEvents[0];
            _bufferedActionEvents.RemoveAt(0);
            return true;
        }
        return TryPollActionEventCore(null, out e);
    }

    public bool TryPollActionEvent(ulong requestId, out GuaActionEvent e)
    {
        ArgumentOutOfRangeException.ThrowIfZero(requestId);
        var bufferedIndex = _bufferedActionEvents.FindIndex(candidate => candidate.RequestId == requestId);
        if (bufferedIndex >= 0)
        {
            e = _bufferedActionEvents[bufferedIndex];
            _bufferedActionEvents.RemoveAt(bufferedIndex);
            return true;
        }
        return TryPollActionEventCore(requestId, out e);
    }

    private bool TryPollActionEventCore(ulong? requestId, out GuaActionEvent e)
    {
        var result = Request<ActionEventResult?>(requestId.HasValue
            ? new { type = "poll_events", requestId = requestId.Value }
            : new { type = "poll_events" }, allowNullResult: true);
        if (result is null)
        {
            e = default;
            return false;
        }
        e = new GuaActionEvent(result.RequestId, (GuaActionType)result.Action, result.Succeeded,
            (GuaActionError)result.Error, result.NodeId, result.Value, result.Sensitive,
            result.SessionEpoch, result.FrameSequence, result.Revision);
        return true;
    }

    public bool TryPollEvent(out GuaEvent e)
    {
        while (TryPollActionEventCore(null, out var actionEvent))
        {
            if (actionEvent.Succeeded && actionEvent.Action is GuaActionType.Click or GuaActionType.Focus)
            {
                e = new GuaEvent(actionEvent.Action == GuaActionType.Click ? GuaEventType.Click : GuaEventType.Focus, actionEvent.NodeId);
                return true;
            }
            _bufferedActionEvents.Add(actionEvent);
        }
        e = default;
        return false;
    }

    public void WaitUntilAvailable(TimeSpan timeout)
    {
        var deadline = DateTime.UtcNow + timeout;
        Exception? lastError = null;
        do
        {
            try
            {
                GetUiTree();
                return;
            }
            catch (Exception error)
            {
                lastError = error;
                Thread.Sleep(100);
            }
        }
        while (DateTime.UtcNow < deadline);

        throw new TimeoutException($"Timed out connecting to Gua bridge at {_bridgeUri}.", lastError);
    }

    public string GetCurrentScreen()
    {
        return GetUiTree().Screen;
    }

    public void WaitForScreenTransition(
        IReadOnlySet<string> expectedScreens,
        string? previousScreen,
        bool allowAnyScreenChange,
        TimeSpan timeout)
    {
        var deadline = DateTime.UtcNow + timeout;
        do
        {
            var tree = GetUiTree();
            if (expectedScreens.Contains(tree.Screen) ||
                (allowAnyScreenChange &&
                    previousScreen is not null &&
                    !string.Equals(tree.Screen, previousScreen, StringComparison.Ordinal)))
            {
                return;
            }

            Thread.Sleep(50);
        }
        while (DateTime.UtcNow < deadline);

        var expected = string.Join(", ", expectedScreens);
        throw new TimeoutException($"Timed out waiting for Godot scene. Expected screen [{expected}], current screen did not change from '{previousScreen}'.");
    }

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _socket?.Dispose();
    }

    private GuaRemoteUiTree GetUiTree()
    {
        return Request<GuaRemoteUiTree>(new { type = "get_ui_tree" });
    }

    private TimeSpan ClockPauseResponseTimeout => _requestTimeout > MinimumClockPauseResponseTimeout ? _requestTimeout : MinimumClockPauseResponseTimeout;

    private T Request<T>(object command, bool allowNullResult = false, TimeSpan? responseTimeout = null)
    {
        _requestGate.Wait();
        try
        {
            EnsureConnected();
            var id = _nextId++;
            var payload = JsonSerializer.Serialize(command, command.GetType());
            using var document = JsonDocument.Parse(payload);
            using var output = new MemoryStream();
            using (var writer = new Utf8JsonWriter(output))
            {
                writer.WriteStartObject();
                writer.WriteNumber("id", id);
                foreach (var property in document.RootElement.EnumerateObject())
                {
                    property.WriteTo(writer);
                }
                writer.WriteEndObject();
            }

            Send(output.ToArray());
            while (true)
            {
                var responseJson = ReceiveString(responseTimeout);
                using var response = JsonDocument.Parse(responseJson);
                if (!response.RootElement.TryGetProperty("id", out var responseId) || responseId.GetInt32() != id)
                {
                    continue;
                }

                if (!response.RootElement.GetProperty("ok").GetBoolean())
                {
                    throw new InvalidOperationException(response.RootElement.GetProperty("error").GetString());
                }

                var result = response.RootElement.GetProperty("result").Deserialize<T>(JsonOptions);
                if (result is null && !allowNullResult)
                {
                    throw new InvalidOperationException("Gua bridge returned an empty result.");
                }

                return result!;
            }
        }
        finally { _requestGate.Release(); }
    }

    private async Task<T> RequestAsync<T>(object command, CancellationToken cancellationToken, bool allowNullResult = false, TimeSpan? responseTimeout = null)
    {
        await _requestGate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            await EnsureConnectedAsync(cancellationToken).ConfigureAwait(false);
            var id = _nextId++;
            var payload = BuildRequestPayload(command, id);
            using (var sendTimeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken))
            {
                sendTimeout.CancelAfter(_requestTimeout);
                var socket = _socket ?? throw new InvalidOperationException("Gua bridge WebSocket is not connected.");
                await socket.SendAsync(new ArraySegment<byte>(payload), WebSocketMessageType.Text, true, sendTimeout.Token).ConfigureAwait(false);
            }
            while (true)
            {
                var responseJson = await ReceiveStringAsync(cancellationToken, responseTimeout).ConfigureAwait(false);
                using var response = JsonDocument.Parse(responseJson);
                if (!response.RootElement.TryGetProperty("id", out var responseId) || responseId.GetInt32() != id) continue;
                if (!response.RootElement.GetProperty("ok").GetBoolean())
                    throw new InvalidOperationException(response.RootElement.GetProperty("error").GetString());
                var result = response.RootElement.GetProperty("result").Deserialize<T>(JsonOptions);
                if (result is null && !allowNullResult) throw new InvalidOperationException("Gua bridge returned an empty result.");
                return result!;
            }
        }
        finally { _requestGate.Release(); }
    }

    private static byte[] BuildRequestPayload(object command, int id)
    {
        var payload = JsonSerializer.Serialize(command, command.GetType());
        using var document = JsonDocument.Parse(payload);
        using var output = new MemoryStream();
        using (var writer = new Utf8JsonWriter(output))
        {
            writer.WriteStartObject(); writer.WriteNumber("id", id);
            foreach (var property in document.RootElement.EnumerateObject()) property.WriteTo(writer);
            writer.WriteEndObject();
        }
        return output.ToArray();
    }

    private async Task EnsureConnectedAsync(CancellationToken cancellationToken)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        if (_socket?.State == WebSocketState.Open) return;
        _socket?.Dispose();
        var candidate = _socket = new ClientWebSocket();
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(_requestTimeout);
        try {
            if (_networkEndpoint == null) await candidate.ConnectAsync(_bridgeUri, timeout.Token).ConfigureAwait(false);
            else await _networkEndpoint.ConnectAsync(candidate, timeout.Token).ConfigureAwait(false);
        }
        catch { candidate.Dispose(); _socket = null; throw; }
    }

    private async Task<string> ReceiveStringAsync(CancellationToken cancellationToken, TimeSpan? responseTimeout = null)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(responseTimeout ?? _requestTimeout);
        var buffer = new byte[65536];
        using var stream = new MemoryStream();
        while (true)
        {
            var socket = _socket ?? throw new InvalidOperationException("Gua bridge WebSocket is not connected.");
            var result = await socket.ReceiveAsync(new ArraySegment<byte>(buffer), timeout.Token).ConfigureAwait(false);
            if (result.MessageType == WebSocketMessageType.Close) throw new InvalidOperationException("Gua bridge WebSocket closed.");
            stream.Write(buffer, 0, result.Count);
            if (result.EndOfMessage) return Encoding.UTF8.GetString(stream.ToArray());
        }
    }

    private string RequestRawResult(object command, TimeSpan? responseTimeout = null)
    {
        _requestGate.Wait();
        try
        {
            EnsureConnected();
            var id = _nextId++;
            var payload = JsonSerializer.Serialize(command, command.GetType());
            using var document = JsonDocument.Parse(payload);
            using var output = new MemoryStream();
            using (var writer = new Utf8JsonWriter(output))
            {
                writer.WriteStartObject();
                writer.WriteNumber("id", id);
                foreach (var property in document.RootElement.EnumerateObject())
                {
                    property.WriteTo(writer);
                }
                writer.WriteEndObject();
            }

            Send(output.ToArray());
            while (true)
            {
                var responseJson = ReceiveString(responseTimeout);
                using var response = JsonDocument.Parse(responseJson);
                if (!response.RootElement.TryGetProperty("id", out var responseId) || responseId.GetInt32() != id)
                {
                    continue;
                }

                if (!response.RootElement.GetProperty("ok").GetBoolean())
                {
                    throw new InvalidOperationException(response.RootElement.GetProperty("error").GetString());
                }

                return response.RootElement.GetProperty("result").GetRawText();
            }
        }
        finally { _requestGate.Release(); }
    }

    private void EnsureConnected() => EnsureConnectedAsync(CancellationToken.None).GetAwaiter().GetResult();

    private void Send(byte[] payload)
    {
        using var cts = new CancellationTokenSource(_requestTimeout);
        var socket = _socket ?? throw new InvalidOperationException("Gua bridge WebSocket is not connected.");
        socket.SendAsync(payload, WebSocketMessageType.Text, true, cts.Token).GetAwaiter().GetResult();
    }

    private string ReceiveString(TimeSpan? timeout = null)
    {
        using var cts = new CancellationTokenSource(timeout ?? _requestTimeout);
        var buffer = new byte[65536];
        using var stream = new MemoryStream();
        while (true)
        {
            var socket = _socket ?? throw new InvalidOperationException("Gua bridge WebSocket is not connected.");
            var result = socket.ReceiveAsync(buffer, cts.Token).GetAwaiter().GetResult();
            if (result.MessageType == WebSocketMessageType.Close)
            {
                throw new InvalidOperationException("Gua bridge WebSocket closed.");
            }

            stream.Write(buffer, 0, result.Count);
            if (result.EndOfMessage)
            {
                return Encoding.UTF8.GetString(stream.ToArray());
            }
        }
    }

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNameCaseInsensitive = true,
    };

    private sealed record ActionRequestResult(ulong RequestId);
    private sealed record RemoteClockStatus(bool Installed, string State, double NowMs, double DefaultStepMs, double PendingMs, ulong Generation,
        ulong CompletedOperationSequence = 0, ulong? OperationSequence = null,
        ulong? CompletionSessionEpoch = null, ulong? CompletionAfterFrameSequence = null);
    private sealed record ActionEventResult(
        ulong RequestId, int Action, bool Succeeded, int Error, string NodeId, string Value, bool Sensitive,
        ulong SessionEpoch, ulong FrameSequence, ulong Revision);
    private sealed record ContextStatusResult(
        ulong SessionEpoch, ulong FrameSequence, ulong Revision, uint NodeCount,
        uint PendingRequestCount, uint InFlightRequestCount, uint UnconsumedEventCount,
        uint LogCount, bool HasScreenshot, int FirstPendingAction, string FirstPendingNodeId,
        int FirstEventAction, string FirstEventNodeId, ulong WorldFrameSequence = 0,
        ulong WorldRevision = 0, uint WorldObjectCount = 0);
    private sealed record ResetReportResult(
        int Result, ulong PreviousSessionEpoch, ulong SessionEpoch, uint PendingRequestCount,
        uint InFlightRequestCount, uint UnconsumedEventCount, uint DiscardedNodeCount,
        uint DiscardedPendingRequestCount, uint DiscardedInFlightRequestCount, uint DiscardedEventCount,
        uint DiscardedLogCount, bool DiscardedScreenshot, int FirstPendingAction, string FirstPendingNodeId,
        int FirstEventAction, string FirstEventNodeId, uint DiscardedWorldObjectCount = 0);
}
