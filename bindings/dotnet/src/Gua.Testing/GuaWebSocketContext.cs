using System.Net.WebSockets;
using System.Text;
using System.Text.Json;
using Gua.Core;
using Json.Schema;

namespace Gua.Testing;

public sealed partial class GuaWebSocketContext : IGuaContext, IGuaClockContext, IGuaAsyncClockContext, IGuaWorldContext, IDisposable
{
    private static readonly TimeSpan MinimumClockPauseResponseTimeout = TimeSpan.FromSeconds(11);
    private readonly Uri uri;
    private readonly TimeSpan requestTimeout;
    private readonly SemaphoreSlim requestGate = new(1, 1);
    private readonly object lifetime = new();
    private ClientWebSocket? socket;
    private long connectionGeneration;
    private bool connectionPinned;
    private ulong lastActionReceipt;
    private readonly List<GuaActionEvent> bufferedActionEvents = new();
    private int nextId = 1;
    private volatile bool disposed;
    public GuaWebSocketContext(string bridgeUrl, TimeSpan? requestTimeout = null) { uri = new Uri(bridgeUrl); this.requestTimeout = requestTimeout ?? TimeSpan.FromSeconds(5); }

#if NET10_0_OR_GREATER
    private readonly GuaNetworkBridgeEndpoint? networkEndpoint;
    public GuaWebSocketContext(GuaNetworkBridgeEndpoint endpoint, TimeSpan? requestTimeout = null)
        : this(endpoint.Address.AbsoluteUri, requestTimeout) => networkEndpoint = endpoint;
#endif

    public void WaitUntilAvailable(TimeSpan timeout)
    {
        var deadline = DateTime.UtcNow + timeout; Exception? last = null;
        do { try { GetUiTreeJson(); return; } catch (Exception error) { last = error; Thread.Sleep(100); } } while (DateTime.UtcNow < deadline);
        throw new TimeoutException($"Timed out connecting to Gua bridge at {uri}.", last);
    }

    public GuaRemoteTree GetRemoteTreeV3() => JsonSerializer.Deserialize<GuaRemoteTree>(GetUiTreeV3Json(), JsonOptions)
        ?? throw new InvalidDataException("Missing Gua UI Tree v3.");

    public string GetUiTreeV3Json()
    {
        var channel = new ActionChannel(this);
        channel.RequireExtendedTree(requestTimeout, CancellationToken.None);
        return channel.Tree(requestTimeout, CancellationToken.None, extended: true);
    }

    private static readonly Lazy<JsonSchema> UiTreeSchema = new(() =>
        JsonSchema.FromText(GuaDistribution.ReadSchema("ui-tree.schema.json")));

    // A process host must use the same connection for identification, the
    // first observation and subsequent commands, even if the port is reused.
    internal async Task BindToAdapterAsync(string adapter, string? expectedScreen, CancellationToken token)
    {
        async Task<JsonElement> ReadAsync(string type)
        {
            // Interleaved snapshot pushes must not restart a command's deadline.
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
            deadline.CancelAfter(requestTimeout);
            try
            {
                var reply = await RequestConnectedAsync<JsonElement>(new { type }, deadline.Token, strictEnvelope: true)
                    .ConfigureAwait(false);
                deadline.Token.ThrowIfCancellationRequested();
                return reply;
            }
            catch (WebSocketException) when (deadline.IsCancellationRequested)
            {
                // ClientWebSocket can report the abort caused by cancellation
                // before it reports the cancellation itself.
                throw new OperationCanceledException(deadline.Token);
            }
        }

        await requestGate.WaitAsync(token).ConfigureAwait(false);
        try
        {
            await EnsureConnectedAsync(token).ConfigureAwait(false);
            var version = await ReadAsync("get_version").ConfigureAwait(false);
            RequireDistinctFields(version);
            var adapters = version.GetProperty("adapterVersions");
            RequireDistinctFields(adapters);
            if (!adapters.TryGetProperty(adapter, out var value) || string.IsNullOrWhiteSpace(value.GetString()))
                throw new InvalidDataException("The expected Gua adapter is missing.");

            while (true)
            {
                var tree = await ReadAsync("get_ui_tree").ConfigureAwait(false);
                RequireDistinctFields(tree);
                var screen = tree.GetProperty("screen").GetString();
                _ = tree.GetProperty("revision").GetUInt64();
                if (tree.GetProperty("schemaVersion").GetInt32() != 2 || tree.GetProperty("sessionEpoch").GetUInt64() == 0 ||
                    string.IsNullOrEmpty(screen) || tree.GetProperty("nodes").ValueKind != JsonValueKind.Array)
                    throw new InvalidDataException("Invalid Gua UI observation.");
                // A valid completed frame may have no controls. Frame zero is
                // the pre-publication snapshot (including just after reset).
                if (tree.GetProperty("frameSequence").GetUInt64() > 0 && (expectedScreen == null || screen == expectedScreen))
                {
                    if (!UiTreeSchema.Value.Evaluate(tree).IsValid)
                        throw new InvalidDataException("Invalid Gua UI tree.");
                    connectionPinned = true;
                    return;
                }
                await Task.Delay(25, token).ConfigureAwait(false);
            }
        }
        finally { requestGate.Release(); }
    }

    public string GetUiTreeJson() => Raw(new { type = "get_ui_tree" });
    public GuaRemoteTree GetRemoteTree() => Request<GuaRemoteTree>(new { type = "get_ui_tree" });
    public GuaClockStatus GetClockStatus() => ToClockStatus(Request<RemoteClockStatus>(new { type = "get_clock" }));
    public GuaClockResult InstallClock(TimeSpan? initialTime = null, TimeSpan? step = null)
    { Request<RemoteClockStatus>(ClockCommand("clock_install", "initialTimeMs", (initialTime ?? TimeSpan.Zero).TotalMilliseconds, step)); return GuaClockResult.Ok; }
    public async Task<GuaClockResult> InstallClockAsync(TimeSpan? initialTime = null, TimeSpan? step = null, CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(ClockCommand("clock_install", "initialTimeMs", (initialTime ?? TimeSpan.Zero).TotalMilliseconds, step), cancellationToken).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }
    public GuaClockResult PauseClock() { Request<RemoteClockStatus>(new { type = "clock_pause" }, responseTimeout: ClockPauseResponseTimeout); return GuaClockResult.Ok; }
    public async Task<GuaClockResult> PauseClockAsync(CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(new { type = "clock_pause" }, cancellationToken, responseTimeout: ClockPauseResponseTimeout).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }
    public GuaClockResult RunClockFor(TimeSpan duration, TimeSpan? step = null)
    {
        var status = Request<RemoteClockStatus>(ClockCommand("clock_run_for", "durationMs", duration.TotalMilliseconds, step));
        if (status.CompletionSessionEpoch is not { } completionEpoch || status.CompletionAfterFrameSequence is not { } completionFrame ||
            status.OperationSequence is not { } operationSequence)
            throw new NotSupportedException("The connected runtime does not provide correlated clock completion.");
        var deadline = DateTime.UtcNow + requestTimeout;
        while (DateTime.UtcNow < deadline)
        {
            var context = GetContextStatus();
            if (context.SessionEpoch != completionEpoch) throw new InvalidOperationException("stale_session");
            if (status.CompletedOperationSequence >= operationSequence && context.FrameSequence > completionFrame) return GuaClockResult.Ok;
            Thread.Sleep(5);
            status = Request<RemoteClockStatus>(new { type = "get_clock" });
        }
        throw new TimeoutException("Timed out waiting for Gua clock run_for host completion.");
    }
    public async Task<GuaClockResult> RunClockForAsync(TimeSpan duration, TimeSpan? step = null, CancellationToken cancellationToken = default)
    {
        var status = await RequestAsync<RemoteClockStatus>(ClockCommand("clock_run_for", "durationMs", duration.TotalMilliseconds, step), cancellationToken).ConfigureAwait(false);
        if (status.CompletionSessionEpoch is not { } completionEpoch || status.CompletionAfterFrameSequence is not { } completionFrame ||
            status.OperationSequence is not { } operationSequence)
            throw new NotSupportedException("The connected runtime does not provide correlated clock completion.");
        var deadline = DateTime.UtcNow + requestTimeout;
        while (DateTime.UtcNow < deadline)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var context = await RequestAsync<Status>(new { type = "get_context_status" }, cancellationToken).ConfigureAwait(false);
            if (context.SessionEpoch != completionEpoch) throw new InvalidOperationException("stale_session");
            if (status.CompletedOperationSequence >= operationSequence && context.FrameSequence > completionFrame) return GuaClockResult.Ok;
            await Task.Delay(5, cancellationToken).ConfigureAwait(false);
            status = await RequestAsync<RemoteClockStatus>(new { type = "get_clock" }, cancellationToken).ConfigureAwait(false);
        }
        throw new TimeoutException("Timed out waiting for Gua clock run_for host completion.");
    }
    public GuaClockResult ResumeClock() { Request<RemoteClockStatus>(new { type = "clock_resume" }); return GuaClockResult.Ok; }
    public async Task<GuaClockResult> ResumeClockAsync(CancellationToken cancellationToken = default)
    {
        await RequestAsync<RemoteClockStatus>(new { type = "clock_resume" }, cancellationToken).ConfigureAwait(false);
        return GuaClockResult.Ok;
    }
    private static GuaClockStatus ToClockStatus(RemoteClockStatus value) => new(value.Installed,
        string.Equals(value.State, "paused", StringComparison.Ordinal), value.NowMs, value.DefaultStepMs, value.PendingMs, value.Generation);
    private static Dictionary<string, object> ClockCommand(string type, string valueName, double value, TimeSpan? step)
    { var command = new Dictionary<string, object> { ["type"] = type, [valueName] = value }; if (step.HasValue) command["stepMs"] = step.Value.TotalMilliseconds; return command; }
    public string GetDiagnosticsJson() => Raw(new { type = "get_diagnostics" });
    public GuaSemanticLintReport AnalyzeSemanticLint(bool includeWorld = true) => GuaSemanticLintReport.Parse(Raw(new { type = "semantic_lint", includeWorld }));
    public GuaVersion GetVersion() => GuaVersion.Parse(Raw(new { type = "get_version" }));
    public string GetScreenshotJson() => Raw(new { type = "get_screenshot" });
    public GuaCapturedScreenshot CaptureScreenshot(TimeSpan timeout, ulong? afterFrameSequence = null)
    {
        try { return GuaCapturedScreenshot.Parse(Raw(new { type = "capture_screenshot", afterFrameSequence, timeoutMs = Math.Max(1, (int)timeout.TotalMilliseconds) }, timeout + requestTimeout)); }
        catch (InvalidOperationException error) when (error.Message.Contains("headless")) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.Headless, "Viewport capture is unavailable in headless mode.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("rendering_disabled")) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.RenderingDisabled, "Viewport rendering is disabled.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("unsupported")) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.Unsupported, "The connected adapter does not support viewport capture.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("timed out")) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.Timeout, $"Viewport capture timed out after {timeout:g}.", error); }
        catch (InvalidOperationException error) when (error.Message.Contains("stale_session")) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.StaleSession, "The screenshot request belongs to a stale session.", error); }
        catch (OperationCanceledException error) { throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.Timeout, $"Viewport capture timed out after {timeout:g}.", error); }
    }
    public GuaNodeState GetNodeState(string id) { var node = Tree().Nodes.FirstOrDefault(n => n.Id == id) ?? throw new InvalidOperationException($"Gua node not found: {id}"); return new(node.Visible, node.Enabled); }
    public string FindNodeById(string id) => Tree().Nodes.FirstOrDefault(n => n.Id == id)?.Id ?? throw new InvalidOperationException($"Gua node not found by id: {id}");
    public string FindNodeByRole(string role, string? name = null) => (role is "tree" or "treeitem" ? GetRemoteTreeV3() : Tree()).Nodes.FirstOrDefault(n => n.Role == role && (name == null || n.Label == name))?.Id ?? throw new InvalidOperationException($"Gua node not found by role: {role}, {name}");
    public string FindNodeByText(string text) => Tree().Nodes.FirstOrDefault(n => n.Text == text || n.Label == text)?.Id ?? throw new InvalidOperationException($"Gua node not found by text: {text}");
    public GuaQueryResult Query(GuaSelector selector)
    {
        if (selector == null) throw new ArgumentNullException(nameof(selector));
        return Request<GuaQueryResult>(SelectorCommand(selector));
    }
    private static object SelectorCommand(GuaSelector selector) =>
        new { type = "query_nodes", selectorId = selector.Id, idMatch = (int)selector.IdMatch, role = selector.Role, roleMatch = (int)selector.RoleMatch,
            name = selector.Name, nameMatch = (int)selector.NameMatch, text = selector.Text, textMatch = (int)selector.TextMatch, parentId = selector.ParentId,
            directChild = selector.DirectChild ? 1 : 0, visible = (int)selector.Visible, enabled = (int)selector.Enabled };
    public bool EnqueueClick(string id)
    {
        new ActionChannel(this).SendAction(new { type = "click_node", nodeId = id }, requestTimeout,
            CancellationToken.None, allowLegacyNull: true).GetAwaiter().GetResult();
        return true;
    }
    internal static bool ValidBranchAction(GuaActionRequest request) =>
        !string.IsNullOrEmpty(request.NodeId) && string.IsNullOrEmpty(request.Value) && string.IsNullOrEmpty(request.Key) &&
        request is { BoolValue: false, DeltaX: 0, DeltaY: 0, Modifiers: 0, ScrollUnit: 0, Sensitive: false };

    private static object ActionCommand(GuaActionRequest request)
    {
        var type = request.Action switch { GuaActionType.Click => "click_node", GuaActionType.Focus => "focus_node", GuaActionType.SetValue => "set_value", GuaActionType.SetChecked => "set_checked", GuaActionType.Select => "select", GuaActionType.Scroll => "scroll", GuaActionType.Expand => "expand", GuaActionType.Collapse => "collapse",
            GuaActionType.PressKey => "press_key", _ => throw new ArgumentOutOfRangeException(nameof(request)) };
        if (request.Action is GuaActionType.Expand or GuaActionType.Collapse)
            return new { type, nodeId = request.NodeId };
        return new { type, nodeId = request.NodeId, value = request.Value, deltaX = request.DeltaX, deltaY = request.DeltaY,
            @checked = request.BoolValue, key = request.Key, modifiers = request.Modifiers, sensitive = request.Sensitive, scrollUnit = request.ScrollUnit };
    }
    public GuaActionError EnqueueAction(GuaActionRequest request, out ulong requestId)
    {
        var (error, id) = new ActionChannel(this).Enqueue(request, requestTimeout, CancellationToken.None);
        requestId = id;
        return error;
    }
    public bool TryPollActionEvent(out GuaActionEvent e) => Poll(null, out e);
    public bool TryPollActionEvent(ulong requestId, out GuaActionEvent e)
    {
        if (requestId == 0) throw new ArgumentOutOfRangeException(nameof(requestId));
        return Poll(requestId, out e);
    }
    private bool Poll(ulong? requestId, out GuaActionEvent e, bool legacy = false)
    {
        var result = new ActionChannel(this).Poll(requestId, requestTimeout, CancellationToken.None, legacy)
            .GetAwaiter().GetResult();
        e = result.GetValueOrDefault();
        return result.HasValue;
    }
    private static bool IsLegacyEvent(GuaActionEvent e) =>
        e.Succeeded && e.Action is GuaActionType.Click or GuaActionType.Focus;

    public bool TryPollEvent(out GuaEvent e)
    {
        while (Poll(null, out var actionEvent, legacy: true))
        {
            if (IsLegacyEvent(actionEvent))
            {
                e = new GuaEvent(actionEvent.Action == GuaActionType.Click ? GuaEventType.Click : GuaEventType.Focus, actionEvent.NodeId);
                return true;
            }
        }
        e = default;
        return false;
    }
    public GuaContextStatus GetContextStatus() { var s = Request<Status>(new { type = "get_context_status" }); return new(s.SessionEpoch, s.FrameSequence, s.Revision, s.NodeCount, s.PendingRequestCount, s.InFlightRequestCount, s.UnconsumedEventCount, s.LogCount, s.HasScreenshot, Action(s.FirstPendingAction), s.FirstPendingNodeId, Action(s.FirstEventAction), s.FirstEventNodeId) { WorldFrameSequence = s.WorldFrameSequence, WorldRevision = s.WorldRevision, WorldObjectCount = s.WorldObjectCount }; }
    public GuaResetReport Reset(GuaResetOptions? options = null)
    {
        options ??= new(); var epoch = options.ExpectedSessionEpoch ?? GetContextStatus().SessionEpoch;
        var r = Request<ResetResult>(new { type = "reset_context", expectedSessionEpoch = epoch, flags = (uint)options.Targets, flagsVersion = 2, strict = options.Strict });
        return new((GuaResetResult)r.Result, r.PreviousSessionEpoch, r.SessionEpoch, r.PendingRequestCount, r.InFlightRequestCount, r.UnconsumedEventCount,
            r.DiscardedNodeCount, r.DiscardedPendingRequestCount, r.DiscardedInFlightRequestCount, r.DiscardedEventCount, r.DiscardedLogCount, r.DiscardedScreenshot,
            Action(r.FirstPendingAction), r.FirstPendingNodeId, Action(r.FirstEventAction), r.FirstEventNodeId) { DiscardedWorldObjectCount = r.DiscardedWorldObjectCount };
    }
    private static GuaActionType? Action(int value) => value == 0 ? null : (GuaActionType)value;
    private GuaRemoteTree Tree() => GetRemoteTree();

    private TimeSpan ClockPauseResponseTimeout => requestTimeout > MinimumClockPauseResponseTimeout ? requestTimeout : MinimumClockPauseResponseTimeout;

    private T Request<T>(object command, bool allowNull = false, TimeSpan? responseTimeout = null)
    {
        requestGate.Wait();
        try
        {
            EnsureConnected(); var id = nextId++; var bytes = Envelope(id, command); Send(bytes);
            while (true)
            {
                using var document = JsonDocument.Parse(Receive(responseTimeout)); var root = document.RootElement;
                if (!root.TryGetProperty("id", out var responseId) || responseId.GetInt32() != id) continue;
                if (!root.GetProperty("ok").GetBoolean()) throw new InvalidOperationException(ReadError(root));
                var result = root.GetProperty("result").Deserialize<T>(JsonOptions); if (result == null && !allowNull) throw new InvalidOperationException("Gua bridge returned an empty result."); return result!;
            }
        }
        finally { requestGate.Release(); }
    }
    private async Task<T> RequestAsync<T>(object command, CancellationToken cancellationToken, bool allowNull = false, TimeSpan? responseTimeout = null)
    {
        await requestGate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            await EnsureConnectedAsync(cancellationToken).ConfigureAwait(false);
            return await RequestConnectedAsync<T>(command, cancellationToken, allowNull, responseTimeout).ConfigureAwait(false);
        }
        finally { requestGate.Release(); }
    }
    // Caller holds requestGate and has established the connection.
    private async Task<T> RequestConnectedAsync<T>(object command, CancellationToken cancellationToken, bool allowNull = false, TimeSpan? responseTimeout = null, bool strictEnvelope = false)
    {
        var id = nextId++; var bytes = Envelope(id, command);
        using (var sendTimeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken))
        {
            sendTimeout.CancelAfter(requestTimeout);
            await socket!.SendAsync(new ArraySegment<byte>(bytes), WebSocketMessageType.Text, true, sendTimeout.Token).ConfigureAwait(false);
        }
        while (true)
        {
            using var document = JsonDocument.Parse(await ReceiveAsync(cancellationToken, responseTimeout).ConfigureAwait(false)); var root = document.RootElement;
            if (strictEnvelope) RequireDistinctFields(root);
            if (!root.TryGetProperty("id", out var responseId))
            {
                if (strictEnvelope && (!root.TryGetProperty("type", out var type) || type.GetString() != "snapshot"))
                    throw new InvalidDataException("Missing Gua response ID.");
                continue;
            }
            if (responseId.GetInt32() != id)
            {
                if (strictEnvelope) throw new InvalidDataException("Gua response ID mismatch.");
                continue;
            }
            if (!root.GetProperty("ok").GetBoolean())
            {
                if (strictEnvelope && root.TryGetProperty("result", out _))
                    throw new InvalidDataException("Contradictory Gua failure response.");
                var error = ReadError(root);
                if (strictEnvelope) throw new RemoteCommandRejectedException(error);
                throw new InvalidOperationException(error);
            }
            if (strictEnvelope && root.TryGetProperty("error", out _))
                throw new InvalidDataException("Contradictory Gua success response.");
            var result = root.GetProperty("result").Deserialize<T>(JsonOptions); if (result == null && !allowNull) throw new InvalidOperationException("Gua bridge returned an empty result."); return result!;
        }
    }

    public async Task<GuaCapturedScreenshot> CaptureNextScreenshotAsync(TimeSpan timeout, CancellationToken cancellationToken = default)
    {
        if (timeout.TotalMilliseconds < 1 || timeout.TotalMilliseconds > int.MaxValue)
            throw new ArgumentOutOfRangeException(nameof(timeout));
        await requestGate.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            await EnsureConnectedAsync(cancellationToken).ConfigureAwait(false);
            var status = await RequestConnectedAsync<JsonElement>(new { type = "get_context_status" }, cancellationToken).ConfigureAwait(false);
            var epoch = status.GetProperty("sessionEpoch").GetUInt64();
            var frame = status.GetProperty("frameSequence").GetUInt64();
            var result = await RequestConnectedAsync<JsonElement>(new { type = "capture_screenshot", afterFrameSequence = frame,
                timeoutMs = (int)timeout.TotalMilliseconds }, cancellationToken, responseTimeout: timeout + requestTimeout).ConfigureAwait(false);
            var shot = GuaCapturedScreenshot.Parse(result.GetRawText());
            if (shot.RequestId == 0 || shot.SessionEpoch != epoch || shot.FrameSequence <= frame)
                throw new GuaRemoteScreenshotException(GuaRemoteScreenshotError.StaleSession, "Capture did not return a new frame from the observed session.");
            return shot;
        }
        finally { requestGate.Release(); }
    }

    private string Raw(object command, TimeSpan? responseTimeout = null, long? observeGeneration = null,
        bool ignoreStaleObserve = false, Action<long>? onConnection = null)
    {
        requestGate.Wait();
        try
        {
            if (observeGeneration.HasValue && (disposed || socket?.State != WebSocketState.Open || observeGeneration.Value != connectionGeneration)) {
                if (ignoreStaleObserve) return "null";
                throw new InvalidOperationException("Observe subscription belongs to an inactive connection.");
            }
            EnsureConnected(); onConnection?.Invoke(connectionGeneration); var id = nextId++; Send(Envelope(id, command));
            while (true)
            {
                using var document = JsonDocument.Parse(Receive(responseTimeout));
                var root = document.RootElement;
                if (!root.TryGetProperty("id", out var responseId) || responseId.GetInt32() != id) continue;
                if (!root.GetProperty("ok").GetBoolean()) throw new RemoteCommandRejectedException(ReadError(root));
                return root.GetProperty("result").GetRawText();
            }
        }
        finally { requestGate.Release(); }
    }

    private string? ReadError(JsonElement response)
    {
        var message = response.GetProperty("error").GetString();
#if NET10_0_OR_GREATER
        if (networkEndpoint != null) return networkEndpoint.RedactKey(message);
#endif
        return message;
    }

    private sealed class RemoteCommandRejectedException(string? message) : InvalidOperationException(message);
    private static byte[] Envelope(int id, object command)
    {
        using var source = JsonDocument.Parse(JsonSerializer.Serialize(command, command.GetType())); using var stream = new MemoryStream();
        using (var writer = new Utf8JsonWriter(stream)) { writer.WriteStartObject(); writer.WriteNumber("id", id); foreach (var property in source.RootElement.EnumerateObject()) property.WriteTo(writer); writer.WriteEndObject(); }
        return stream.ToArray();
    }
    private void EnsureConnected() => EnsureConnectedAsync(CancellationToken.None).GetAwaiter().GetResult();

    private async Task EnsureConnectedAsync(CancellationToken cancellationToken)
    {
        ClientWebSocket candidate;
        lock (lifetime)
        {
            if (disposed) throw new ObjectDisposedException(nameof(GuaWebSocketContext));
            if (socket?.State == WebSocketState.Open) return;
            if (connectionPinned) throw new InvalidOperationException("The bound Gua connection is no longer active.");
            socket?.Dispose();
            candidate = socket = new ClientWebSocket();
        }
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(requestTimeout);
        try {
#if NET10_0_OR_GREATER
            if (networkEndpoint != null) await networkEndpoint.ConnectAsync(candidate, timeout.Token).ConfigureAwait(false);
            else
#endif
                await candidate.ConnectAsync(uri, timeout.Token).ConfigureAwait(false);
            timeout.Token.ThrowIfCancellationRequested();
            if (disposed) throw new ObjectDisposedException(nameof(GuaWebSocketContext));
            bufferedActionEvents.Clear();
            lastActionReceipt = 0;
            connectionGeneration++;
        }
        catch
        {
            candidate.Dispose();
            socket = null;
            timeout.Token.ThrowIfCancellationRequested();
            throw;
        }
    }
    private void Send(byte[] payload) { using var cts = new CancellationTokenSource(requestTimeout); socket!.SendAsync(new ArraySegment<byte>(payload), WebSocketMessageType.Text, true, cts.Token).GetAwaiter().GetResult(); }
    private string Receive(TimeSpan? timeout = null)
    {
        using var cts = new CancellationTokenSource(timeout ?? requestTimeout); var buffer = new byte[65536]; using var stream = new MemoryStream();
        while (true) { var result = socket!.ReceiveAsync(new ArraySegment<byte>(buffer), cts.Token).GetAwaiter().GetResult(); if (result.MessageType == WebSocketMessageType.Close) throw new InvalidOperationException("Gua bridge WebSocket closed."); stream.Write(buffer, 0, result.Count); if (result.EndOfMessage) return Encoding.UTF8.GetString(stream.ToArray()); }
    }
    private async Task<string> ReceiveAsync(CancellationToken cancellationToken, TimeSpan? responseTimeout = null)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken); timeout.CancelAfter(responseTimeout ?? requestTimeout); var buffer = new byte[65536]; using var stream = new MemoryStream();
        while (true) { var result = await socket!.ReceiveAsync(new ArraySegment<byte>(buffer), timeout.Token).ConfigureAwait(false); if (result.MessageType == WebSocketMessageType.Close) throw new InvalidOperationException("Gua bridge WebSocket closed."); stream.Write(buffer, 0, result.Count); if (result.EndOfMessage) return Encoding.UTF8.GetString(stream.ToArray()); }
    }
    public void Dispose()
    {
        // Never wait on requestGate here. A pending receive must be interrupted.
        ClientWebSocket? active;
        lock (lifetime)
        {
            if (disposed) return;
            disposed = true;
            active = socket;
        }
        active?.Dispose();
    }
    private static readonly JsonSerializerOptions JsonOptions = new() { PropertyNameCaseInsensitive = true };

    private sealed record RemoteClockStatus(bool Installed, string State, double NowMs, double DefaultStepMs, double PendingMs, ulong Generation,
        ulong CompletedOperationSequence = 0, ulong? OperationSequence = null,
        ulong? CompletionSessionEpoch = null, ulong? CompletionAfterFrameSequence = null);
    private sealed record Status(ulong SessionEpoch, ulong FrameSequence, ulong Revision, uint NodeCount, uint PendingRequestCount, uint InFlightRequestCount, uint UnconsumedEventCount, uint LogCount, bool HasScreenshot, int FirstPendingAction, string FirstPendingNodeId, int FirstEventAction, string FirstEventNodeId, ulong WorldFrameSequence = 0, ulong WorldRevision = 0, uint WorldObjectCount = 0);
    private sealed record ResetResult(int Result, ulong PreviousSessionEpoch, ulong SessionEpoch, uint PendingRequestCount, uint InFlightRequestCount, uint UnconsumedEventCount, uint DiscardedNodeCount, uint DiscardedPendingRequestCount, uint DiscardedInFlightRequestCount, uint DiscardedEventCount, uint DiscardedLogCount, bool DiscardedScreenshot, int FirstPendingAction, string FirstPendingNodeId, int FirstEventAction, string FirstEventNodeId, uint DiscardedWorldObjectCount = 0);
}
