using System.Net.WebSockets;
using System.Text.Json;
using Gua.Core;

namespace Gua.Testing;

public sealed partial class GuaWebSocketContext
{
    internal sealed class InvalidReceiptException(ulong id) : IOException("Invalid Gua action receipt.")
    {
        internal ulong RequestId { get; } = id;
    }

    private static void RequireDistinctFields(JsonElement value)
    {
        var keys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var field in value.EnumerateObject())
            if (!keys.Add(field.Name)) throw new InvalidDataException("Duplicate Gua response field.");
    }

    // One logical operation can span many commands. A reconnect must not pair
    // an earlier receipt with a recycled request ID from a different process.
    internal sealed class ActionChannel(GuaWebSocketContext bridge)
    {
        private long? generation;
        private bool treeItems;

        private Task<JsonElement> Request(object command, TimeSpan remaining, CancellationToken token) =>
            Connected(remaining, token, ct => bridge.RequestConnectedAsync<JsonElement>(command, ct, strictEnvelope: true));

        // Receipt ordering and legacy event buffering are part of the same
        // critical section as their wire operations.
        private async Task<T> Connected<T>(TimeSpan remaining, CancellationToken token, Func<CancellationToken, Task<T>> send)
        {
            using var budget = CancellationTokenSource.CreateLinkedTokenSource(token);
            if (remaining <= TimeSpan.Zero) throw new OperationCanceledException(token);
            budget.CancelAfter(remaining < bridge.requestTimeout ? remaining : bridge.requestTimeout);
            await bridge.requestGate.WaitAsync(budget.Token).ConfigureAwait(false);
            try
            {
                if (!generation.HasValue)
                {
                    await bridge.EnsureConnectedAsync(budget.Token).ConfigureAwait(false);
                    generation = bridge.connectionGeneration;
                }
                if (bridge.disposed || bridge.socket?.State != WebSocketState.Open || generation != bridge.connectionGeneration)
                    throw new InvalidOperationException("Inactive Gua action connection.");
                budget.Token.ThrowIfCancellationRequested();
                try
                {
                    return await send(budget.Token).ConfigureAwait(false);
                }
                catch (RemoteCommandRejectedException) { throw; }
                catch (Exception) when (bridge.disposed) { throw new ObjectDisposedException(nameof(GuaWebSocketContext)); }
                catch
                {
                    // Do not let a late or malformed reply become another command's response.
                    bridge.socket?.Abort();
                    throw;
                }
            }
            finally { bridge.requestGate.Release(); }
        }

        // Locators have always dispatched an immediately actionable request
        // before returning the pending Task to a host on the calling thread.
        // Keep these exchanges bounded by Connected's deadline and token.
        // Retry delays and host completion polling remain asynchronous.
        internal void RequireExtendedTree(TimeSpan remaining, CancellationToken token, string? group = null)
        {
            var version = Request(new { type = "get_version" }, remaining, token).GetAwaiter().GetResult();
            RequireDistinctFields(version);
            var features = version.GetProperty("capabilities").EnumerateArray().Select(item => item.GetString()).ToArray();
            if (!features.Contains("semantic_ui_tree_v3") || (group is not null && !features.Contains(group)))
                throw new NotSupportedException("The Gua host does not support this extended UI operation.");
            treeItems = features.Contains("ui_tree_items_v1");
        }

        internal string Tree(TimeSpan remaining, CancellationToken token, bool extended = false)
        {
            var tree = Request(new { type = extended ? "get_ui_tree_v3" : "get_ui_tree" }, remaining, token).GetAwaiter().GetResult();
            RequireDistinctFields(tree);
            if (extended && tree.GetProperty("schemaVersion").GetInt32() != 3)
                throw new InvalidDataException("Expected a Gua UI Tree v3 response.");
            return tree.GetRawText();
        }

        internal GuaQueryResult Query(GuaSelector selector, TimeSpan remaining, CancellationToken token)
        {
            var value = Request(SelectorCommand(selector), remaining, token).GetAwaiter().GetResult();
            RequireDistinctFields(value);
            _ = value.GetProperty("valid").GetBoolean();
            foreach (var match in value.GetProperty("matches").EnumerateArray())
            {
                RequireDistinctFields(match);
                if (string.IsNullOrEmpty(match.GetProperty("id").GetString()))
                    throw new InvalidDataException("Missing Gua query match ID.");
            }
            return value.Deserialize<GuaQueryResult>(JsonOptions) ?? throw new InvalidDataException("Missing Gua query result.");
        }

        internal Task<ulong> SendAction(object command, TimeSpan remaining, CancellationToken token, bool allowLegacyNull = false) =>
            Connected(remaining, token, async ct =>
            {
                var value = await bridge.RequestConnectedAsync<JsonElement>(command, ct, strictEnvelope: true)
                    .ConfigureAwait(false);
                // A bridge with only the historical click_node callback returns null.
                // EnqueueClick never waits for completion, but any ID still belongs to this connection.
                if (allowLegacyNull && value.ValueKind == JsonValueKind.Null) return 0UL;
                RequireDistinctFields(value);
                var receipt = value.GetProperty("requestId").GetUInt64();
                if (receipt <= bridge.lastActionReceipt) throw new InvalidReceiptException(receipt);
                bridge.lastActionReceipt = receipt;
                return receipt;
            });

        internal (GuaActionError, ulong) Enqueue(GuaActionRequest request, TimeSpan remaining, CancellationToken token)
        {
            try
            {
                if (!treeItems && request.Action is GuaActionType.Expand or GuaActionType.Collapse)
                {
                    var started = System.Diagnostics.Stopwatch.StartNew();
                    try { RequireExtendedTree(remaining, token, "ui_tree_items_v1"); }
                    catch (NotSupportedException) { return (GuaActionError.Unsupported, 0); }
                    remaining -= started.Elapsed;
                }
                if (request.Action is GuaActionType.Expand or GuaActionType.Collapse && !ValidBranchAction(request))
                    return (GuaActionError.InvalidValue, 0);
                var id = SendAction(ActionCommand(request), remaining, token).GetAwaiter().GetResult();
                return (GuaActionError.None, id);
            }
            catch (RemoteCommandRejectedException error)
            {
                return (error.Message switch
                {
                    "Gua action rejected: node_not_found" => GuaActionError.NodeNotFound,
                    "Gua action rejected: hidden" => GuaActionError.Hidden,
                    "Gua action rejected: disabled" => GuaActionError.Disabled,
                    "Gua action rejected: unsupported" => GuaActionError.Unsupported,
                    "Gua action rejected: invalid_value" => GuaActionError.InvalidValue,
                    "Gua action rejected: stale_guard" => GuaActionError.StaleGuard,
                    _ => GuaActionError.InvalidArgument
                }, 0);
            }
        }

        internal async Task<ulong> Epoch(TimeSpan remaining, CancellationToken token)
        {
            var value = await Request(new { type = "get_context_status" }, remaining, token).ConfigureAwait(false);
            RequireDistinctFields(value);
            var epoch = value.GetProperty("sessionEpoch").GetUInt64();
            if (epoch == 0) throw new InvalidDataException("Missing Gua session epoch.");
            return epoch;
        }

        internal Task<GuaActionEvent?> Poll(ulong? requestId, TimeSpan remaining, CancellationToken token,
            bool legacy = false) => Connected<GuaActionEvent?>(remaining, token, async ct =>
        {
            var buffer = bridge.bufferedActionEvents;
            if (!legacy && buffer.Count != 0)
            {
                var index = requestId.HasValue ? buffer.FindIndex(e => e.RequestId == requestId) : 0;
                if (index >= 0)
                {
                    var pending = buffer[index];
                    buffer.RemoveAt(index);
                    return pending;
                }
            }
            object command = requestId.HasValue ? new { type = "poll_events", requestId } : new { type = "poll_events" };
            var value = await bridge.RequestConnectedAsync<JsonElement>(command, ct, strictEnvelope: true)
                .ConfigureAwait(false);
            if (value.ValueKind == JsonValueKind.Null) return null;
            RequireDistinctFields(value);
            var epoch = value.GetProperty("sessionEpoch").GetUInt64();
            if (epoch == 0) throw new InvalidDataException("Missing Gua session epoch.");
            var result = new GuaActionEvent(value.GetProperty("requestId").GetUInt64(),
                (GuaActionType)value.GetProperty("action").GetInt32(), value.GetProperty("succeeded").GetBoolean(),
                (GuaActionError)value.GetProperty("error").GetInt32(),
                value.GetProperty("nodeId").GetString() ?? throw new InvalidDataException(),
                value.GetProperty("value").GetString() ?? throw new InvalidDataException(),
                value.GetProperty("sensitive").GetBoolean(), epoch, value.GetProperty("frameSequence").GetUInt64(),
                value.GetProperty("revision").GetUInt64());
            if (legacy && !IsLegacyEvent(result)) buffer.Add(result);
            return result;
        });
    }
}
