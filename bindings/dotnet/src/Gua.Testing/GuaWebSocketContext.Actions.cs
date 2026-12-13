using System.Net.WebSockets;
using System.Text.Json;
using Gua.Core;

namespace Gua.Testing;

public sealed partial class GuaWebSocketContext
{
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

        private async Task<JsonElement> Request(object command, TimeSpan remaining, CancellationToken token)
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
                    return await bridge.RequestConnectedAsync<JsonElement>(command, budget.Token, strictEnvelope: true)
                        .ConfigureAwait(false);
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

        internal async Task<string> Tree(TimeSpan remaining, CancellationToken token)
        {
            var tree = await Request(new { type = "get_ui_tree" }, remaining, token).ConfigureAwait(false);
            RequireDistinctFields(tree);
            return tree.GetRawText();
        }

        internal async Task<GuaQueryResult> Query(GuaSelector selector, TimeSpan remaining, CancellationToken token)
        {
            var value = await Request(SelectorCommand(selector), remaining, token).ConfigureAwait(false);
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

        internal async Task<(GuaActionError, ulong)> Enqueue(GuaActionRequest request, TimeSpan remaining, CancellationToken token)
        {
            try
            {
                var value = await Request(ActionCommand(request), remaining, token).ConfigureAwait(false);
                RequireDistinctFields(value);
                return (GuaActionError.None, value.GetProperty("requestId").GetUInt64());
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

        internal async Task<GuaActionEvent?> Poll(ulong requestId, TimeSpan remaining, CancellationToken token)
        {
            var value = await Request(new { type = "poll_events", requestId }, remaining, token).ConfigureAwait(false);
            if (value.ValueKind == JsonValueKind.Null) return null;
            RequireDistinctFields(value);
            var epoch = value.GetProperty("sessionEpoch").GetUInt64();
            if (epoch == 0) throw new InvalidDataException("Missing Gua session epoch.");
            return new GuaActionEvent(value.GetProperty("requestId").GetUInt64(),
                (GuaActionType)value.GetProperty("action").GetInt32(), value.GetProperty("succeeded").GetBoolean(),
                (GuaActionError)value.GetProperty("error").GetInt32(),
                value.GetProperty("nodeId").GetString() ?? throw new InvalidDataException(),
                value.GetProperty("value").GetString() ?? throw new InvalidDataException(),
                value.GetProperty("sensitive").GetBoolean(), epoch, value.GetProperty("frameSequence").GetUInt64(),
                value.GetProperty("revision").GetUInt64());
        }
    }
}
