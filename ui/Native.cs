// Native C ABI bridge to xm6_core.dll and tray-process Win32 helpers.
// Keep this file free of WinRT/WinUI references so headless --background startup never loads WinUI.
// Bridge pattern adapted from Sonago (MIT License). See NOTICE.

using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace HeadphoneControl;

internal static partial class Native
{
    private const string Library = "xm6_core.dll";

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    internal delegate void Wake();

    [LibraryImport(Library, EntryPoint = "xm6_start")]
    [UnmanagedCallConv(CallConvs = [typeof(CallConvCdecl)])]
    private static partial nint StartCore(nint wake);

    [LibraryImport(Library, EntryPoint = "xm6_invoke", StringMarshalling = StringMarshalling.Utf8)]
    [UnmanagedCallConv(CallConvs = [typeof(CallConvCdecl)])]
    private static partial nint InvokeCore(string command);

    [LibraryImport(Library, EntryPoint = "xm6_free")]
    [UnmanagedCallConv(CallConvs = [typeof(CallConvCdecl)])]
    private static partial void Free(nint reply);

    [LibraryImport(Library, EntryPoint = "xm6_stop")]
    [UnmanagedCallConv(CallConvs = [typeof(CallConvCdecl)])]
    internal static partial void Stop();

    [LibraryImport("kernel32.dll")]
    internal static partial uint GetCurrentThreadId();

    [LibraryImport("kernel32.dll")]
    private static partial nint GetCurrentProcess();

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetProcessWorkingSetSize(nint process, nint minSize, nint maxSize);

    internal static void TrimWorkingSet() => SetProcessWorkingSetSize(GetCurrentProcess(), -1, -1);

    [StructLayout(LayoutKind.Sequential)]
    internal struct Msg
    {
        public nint Hwnd;
        public uint Message;
        public nuint WParam;
        public nint LParam;
        public uint Time;
        public int PtX;
        public int PtY;
    }

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool PostThreadMessageW(uint threadId, uint msg, nuint wParam, nint lParam);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool AllowSetForegroundWindow(uint processId);

    [LibraryImport("user32.dll")]
    internal static partial int GetMessageW(out Msg msg, nint hwnd, uint filterMin, uint filterMax);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool TranslateMessage(in Msg msg);

    [LibraryImport("user32.dll")]
    internal static partial nint DispatchMessageW(in Msg msg);

    [LibraryImport("user32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial int MessageBoxW(nint owner, string message, string caption, uint style);

    internal static void ShowStartupError(string message)
    {
        const uint errorIcon = 0x10;
        _ = MessageBoxW(0, message, "Headphone Control", errorIcon);
    }

    internal static bool Start(Wake wake) =>
        Decode(StartCore(Marshal.GetFunctionPointerForDelegate(wake))).Read<bool>();

    internal static T Call<T>(object command) => Execute(JsonSerializer.Serialize(command, CoreJson.Options)).Read<T>();
    internal static void Run(object command) => _ = Call<JsonElement>(command);
    internal static CoreReply Execute(string command) => Decode(InvokeCore(command));

    private static CoreReply Decode(nint pointer)
    {
        try
        {
            var text = Marshal.PtrToStringUTF8(pointer)
                ?? throw new InvalidOperationException("Headphone Control core returned no response.");
            return JsonSerializer.Deserialize<CoreReply>(text, CoreJson.Options)
                ?? throw new InvalidOperationException("Headphone Control core returned an empty response.");
        }
        finally
        {
            Free(pointer);
        }
    }
}
