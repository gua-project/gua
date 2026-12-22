#if NET10_0_OR_GREATER
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;

namespace Gua.Testing;

/// <summary>Authenticated development endpoint. Supply a WS or WSS origin, and provision the key separately.</summary>
public sealed class GuaNetworkBridgeEndpoint
{
    private readonly string networkKey;
    private readonly string? trustedCaFile;
    public Uri Address { get; }

    internal string? RedactKey(string? message) =>
        message?.Replace(networkKey, "[redacted]", StringComparison.OrdinalIgnoreCase);

    public GuaNetworkBridgeEndpoint(string bridgeUrl, string networkKey, string? trustedCaFile = null)
    {
        if (networkKey is null || networkKey.Length != 64 || networkKey.Any(c => c is not (>= '0' and <= '9' or >= 'a' and <= 'f')))
            throw new ArgumentException("A 64-character lowercase hexadecimal key is required.", nameof(networkKey));
        if (!Uri.TryCreate(bridgeUrl, UriKind.Absolute, out var uri) || uri.Scheme is not ("ws" or "wss") ||
            uri.UserInfo.Length != 0 || uri.AbsolutePath != "/" || uri.Query.Length != 0 || uri.Fragment.Length != 0 ||
            bridgeUrl.Contains(networkKey, StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("Supply a WS or WSS bridge host and port without credentials.", nameof(bridgeUrl));
        if (trustedCaFile != null && uri.Scheme != "wss")
            throw new ArgumentException("A private trust anchor requires WSS.", nameof(trustedCaFile));
        Address = uri;
        this.networkKey = networkKey;
        this.trustedCaFile = trustedCaFile;
    }

    /// <summary>Connect a fresh socket and wait for the authentication acknowledgement. The caller owns the socket.</summary>
    public async Task ConnectAsync(ClientWebSocket socket, CancellationToken cancellationToken)
    {
        using var handler = new SocketsHttpHandler { AllowAutoRedirect = false };
        using var ca = trustedCaFile == null ? null : X509Certificate2.CreateFromPem(File.ReadAllText(trustedCaFile));
        if (ca != null) {
            var policy = new X509ChainPolicy { TrustMode = X509ChainTrustMode.CustomRootTrust, RevocationMode = handler.SslOptions.CertificateRevocationCheckMode };
            policy.CustomTrustStore.Add(ca);
            handler.SslOptions.CertificateChainPolicy = policy;
        }
        using var invoker = new HttpMessageInvoker(handler);
        try {
            await socket.ConnectAsync(Address, invoker, cancellationToken).ConfigureAwait(false);
            var key = Encoding.ASCII.GetBytes(networkKey);
            try { await socket.SendAsync(key.AsMemory(), WebSocketMessageType.Text, true, cancellationToken).ConfigureAwait(false); }
            finally { CryptographicOperations.ZeroMemory(key); }

            var bytes = new byte[256];
            int count = 0;
            ValueWebSocketReceiveResult frame;
            do {
                if (count == bytes.Length) throw Rejected();
                frame = await socket.ReceiveAsync(bytes.AsMemory(count), cancellationToken).ConfigureAwait(false);
                if (frame.MessageType != WebSocketMessageType.Text) throw Rejected();
                count += frame.Count;
            } while (!frame.EndOfMessage);
            try {
                using var ack = JsonDocument.Parse(bytes.AsMemory(0, count));
                var root = ack.RootElement;
                if (root.ValueKind != JsonValueKind.Object || !root.TryGetProperty("type", out var type) ||
                    type.ValueKind != JsonValueKind.String || !type.ValueEquals("authenticated") || root.EnumerateObject().Count() != 1) throw Rejected();
            } catch (JsonException) { throw Rejected(); }
        } catch { socket.Abort(); throw; }
    }

    private static InvalidDataException Rejected() => new("Gua bridge authentication was not acknowledged.");
}
#endif
