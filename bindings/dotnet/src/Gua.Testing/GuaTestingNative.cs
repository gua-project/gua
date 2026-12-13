using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json;
using Gua.Core;

[assembly: InternalsVisibleTo("Gua.Testing.Snapshots")]
[assembly: InternalsVisibleTo("Gua.Testing.Visual")]
[assembly: InternalsVisibleTo("Gua.Testing.Recording")]

namespace Gua.Testing;

// Async scheduling, IGuaContext and test framework callbacks stay managed.
// Each invocation copies one immutable result while its SafeHandle is alive.
internal static class GuaTestingNative
{
    private const string Library = "gua_testing";
    internal const int Ok = 0, Pending = 1, Unsupported = -2, Ambiguous = -3, Failed = -5, InvalidRule = -12;
#if NET10_0_OR_GREATER
    private static string LibraryFile => OperatingSystem.IsWindows() ? "gua_testing.dll"
        : OperatingSystem.IsMacOS() ? "libgua_testing.dylib" : "libgua_testing.so";
#endif

    static GuaTestingNative()
    {
#if NET10_0_OR_GREATER
        NativeLibrary.SetDllImportResolver(typeof(GuaTestingNative).Assembly, (name, assembly, path) =>
        {
            if (name != Library) return IntPtr.Zero;
            var file = LibraryFile;
            var directory = Environment.GetEnvironmentVariable("GUA_TESTING_NATIVE_DIR");
            if (!string.IsNullOrWhiteSpace(directory)) return NativeLibrary.Load(Path.Combine(directory, file));
            directory = Environment.GetEnvironmentVariable("GUA_NATIVE_DIR");
            return !string.IsNullOrWhiteSpace(directory) && File.Exists(Path.Combine(directory, file))
                ? NativeLibrary.Load(Path.Combine(directory, file)) : IntPtr.Zero;
        });
#endif
    }

    internal static void RequireV1()
    {
        if (gua_testing_abi_version() != 1)
            throw new NotSupportedException("This version of Gua.Testing requires gua_testing ABI 1.");
    }

    // The standalone file tools also run after every native asset is removed.
    // An explicit override, a bad ABI or a missing entry point must still fail.
    internal static bool CanUseForFiles()
    {
        try { RequireV1(); return true; }
        catch (DllNotFoundException) when (
            string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("GUA_TESTING_NATIVE_DIR")) &&
            string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("GUA_NATIVE_DIR")))
        {
#if NET10_0_OR_GREATER
            if (File.Exists(Path.Combine(AppContext.BaseDirectory, LibraryFile)) ||
                File.Exists(Path.Combine(AppContext.BaseDirectory, "runtimes", RuntimeInformation.RuntimeIdentifier, "native", LibraryFile)))
                throw;
#endif
            return false;
        }
    }

    internal sealed class Result : SafeHandle
    {
        public Result() : base(IntPtr.Zero, true) { }
        public override bool IsInvalid => handle == IntPtr.Zero;
        protected override bool ReleaseHandle() { gua_testing_result_destroy(handle); return true; }
        internal int Status => IsInvalid ? throw new OutOfMemoryException() : gua_testing_result_status(this);
        internal string Json()
        {
            var json = Marshal.PtrToStringUTF8(gua_testing_result_json(this))
                ?? throw new InvalidDataException("Missing native testing result.");
            GC.KeepAlive(this);
            return json;
        }
        internal string Read()
        {
            var code = Status;
            var json = Json();
            return code switch
            {
                Ok => json,
                InvalidRule => throw new ArgumentException("Invalid semantic snapshot rule."),
                _ => throw new InvalidDataException($"Native testing error {code}: {json}")
            };
        }
        internal byte[] Bytes()
        {
            var bytes = gua_testing_result_bytes(this, out var size);
            var result = new byte[checked((int)size.ToUInt64())];
            if (result.Length != 0) Marshal.Copy(bytes, result, 0, result.Length);
            GC.KeepAlive(this);
            return result;
        }
    }

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern uint gua_testing_abi_version();
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void gua_testing_result_destroy(IntPtr result);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern int gua_testing_result_status(Result result);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gua_testing_result_json(Result result);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr gua_testing_result_bytes(Result result, out UIntPtr size);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_resolve_v1(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string before, [MarshalAs(UnmanagedType.LPUTF8Str)] string query,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string after, [MarshalAs(UnmanagedType.LPUTF8Str)] string options);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern int gua_testing_completion_v1(ulong requestId, int action,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? nodeId, ulong epoch, ulong eventId, int eventAction,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string eventNode, ulong eventEpoch, int succeeded, int error);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_snapshot_v1(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string ui, [MarshalAs(UnmanagedType.LPUTF8Str)] string? world,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? baseline, [MarshalAs(UnmanagedType.LPUTF8Str)] string options);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_compare_rgba_v1(
        [In] byte[]? expected, UIntPtr expectedSize, uint expectedWidth, uint expectedHeight,
        [In] byte[] actual, UIntPtr actualSize, uint actualWidth, uint actualHeight,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string options);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_redact_v1(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string data, [MarshalAs(UnmanagedType.LPUTF8Str)] string secrets, int sensitive);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_recording_v1(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string recording);

    internal sealed class Client : SafeHandle
    {
        public Client() : base(IntPtr.Zero, true) { }
        public override bool IsInvalid => handle == IntPtr.Zero;
        protected override bool ReleaseHandle() { gua_testing_client_destroy(handle); return true; }
    }

    internal sealed class Cancellation : SafeHandle
    {
        public Cancellation() : base(IntPtr.Zero, true) { }
        public override bool IsInvalid => handle == IntPtr.Zero;
        protected override bool ReleaseHandle() { gua_testing_cancel_destroy(handle); return true; }
        internal void Request() => gua_testing_cancel_request(this);
    }

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Client gua_testing_loopback_v1(ushort port);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void gua_testing_client_destroy(IntPtr client);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Cancellation gua_testing_cancel_create();
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void gua_testing_cancel_request(Cancellation token);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void gua_testing_cancel_destroy(IntPtr token);
    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    internal static extern Result gua_testing_replay_v1(Client client,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string recording, [MarshalAs(UnmanagedType.LPUTF8Str)] string options,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string secrets, Cancellation cancel);

    internal static bool Correlated(ulong id, GuaActionRequest request, GuaActionEvent result, ulong? epoch)
    {
        RequireV1();
        if (result.SessionEpoch == 0 || result.NodeId is null || result.NodeId.Contains('\0') || request.NodeId?.Contains('\0') == true)
            return false;
        // Legacy IGuaContext implementations may have no epoch metadata. The wire
        // adapter requires the metadata before constructing a GuaActionEvent.
        var code = gua_testing_completion_v1(id, (int)request.Action, request.NodeId,
            result.SessionEpoch.HasValue ? epoch ?? 0 : 0, result.RequestId, (int)result.Action, result.NodeId,
            result.SessionEpoch ?? 0, result.Succeeded ? 1 : 0, (int)result.Error);
        return code is Ok or Failed;
    }
}
