// Win32 windowing helpers used exclusively by the on-demand WinUI frontend windows.
// Panel framing helpers adapted from Sonago (MIT License). See NOTICE.

using System.Runtime.InteropServices;

namespace HeadphoneControl;

internal static partial class WindowInterop
{
    [LibraryImport("user32.dll")]
    internal static partial uint GetDpiForWindow(nint window);

    [LibraryImport("gdi32.dll")]
    private static partial nint CreateRectRgn(int left, int top, int right, int bottom);

    [LibraryImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DeleteObject(nint handle);

    [LibraryImport("user32.dll")]
    private static partial int SetWindowRgn(nint window, nint region, [MarshalAs(UnmanagedType.Bool)] bool redraw);

    internal static void ClipPanel(nint window, int left, int top, int right, int bottom)
    {
        var region = CreateRectRgn(left, top, right, bottom);
        if (region == 0)
            return;
        if (SetWindowRgn(window, region, true) == 0)
            DeleteObject(region);
    }

    [LibraryImport("user32.dll")]
    private static partial nint GetForegroundWindow();

    [LibraryImport("user32.dll")]
    private static partial nint GetAncestor(nint window, uint flags);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetForegroundWindow(nint window);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsIconic(nint window);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool ShowWindow(nint window, int command);

    internal static bool OwnsForegroundWindow(nint window)
    {
        const uint rootOwner = 3;
        return GetAncestor(GetForegroundWindow(), rootOwner) == window;
    }

    internal static void BringToFront(nint window)
    {
        const int swRestore = 9;
        if (IsIconic(window))
            ShowWindow(window, swRestore);
        SetForegroundWindow(window);
    }

    [LibraryImport("dwmapi.dll")]
    private static partial int DwmSetWindowAttribute(nint window, uint attribute, in int value, uint size);

    [LibraryImport("user32.dll")]
    private static partial int GetWindowLongW(nint window, int index);

    [LibraryImport("user32.dll")]
    private static partial int SetWindowLongW(nint window, int index, int value);

    internal static void ConfigurePanelFrame(nint window)
    {
        const int windowStyle = -16;
        const int popup = unchecked((int)0x80000000);
        _ = SetWindowLongW(window, windowStyle, GetWindowLongW(window, windowStyle) | popup);
        const uint cornerPreference = 33;
        const int doNotRound = 1; // WinUI/CompactBackdrop draws the rounded surface.
        _ = DwmSetWindowAttribute(window, cornerPreference, doNotRound, sizeof(int));
        const uint borderColor = 34;
        const int noBorder = -2; // DWMWA_COLOR_NONE
        _ = DwmSetWindowAttribute(window, borderColor, noBorder, sizeof(int));
    }

    internal static void DisableWindowTransitions(nint window)
    {
        const uint transitionsForceDisabled = 3;
        const int disabled = 1;
        _ = DwmSetWindowAttribute(window, transitionsForceDisabled, disabled, sizeof(int));
    }
}
