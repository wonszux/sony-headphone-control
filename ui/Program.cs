// Custom STA entry point that defers WinUI 3 / XAML / D3D11 initialization when launched
// with --background (or on duplicate-instance handoff), keeping idle background RAM minimal.

using System.Runtime.CompilerServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace HeadphoneControl;

internal static class Program
{
    private const uint WmWake = 0x8010; // WM_APP + 16

    [STAThread]
    private static void Main(string[] args)
    {
        bool background = args.Any(a => string.Equals(a, "--background", StringComparison.OrdinalIgnoreCase));
        uint mainThreadId = Native.GetCurrentThreadId();
        int wakeQueued = 0;

        Native.Wake headlessWake = () =>
        {
            if (Interlocked.Exchange(ref wakeQueued, 1) == 0)
            {
                if (!Native.PostThreadMessageW(mainThreadId, WmWake, 0, 0))
                    Interlocked.Exchange(ref wakeQueued, 0);
            }
        };

        try
        {
            if (!Native.Start(headlessWake))
                return; // Another instance is already running and has been signaled.

            string[]? uiActions = background
                ? RunHeadlessLoop(ref wakeQueued)
                : ["open_main"];

            if (uiActions is not null)
            {
                XamlHost.Run(uiActions);
            }
        }
        catch (Exception error)
        {
            LogCrash("Startup", error);
            Native.ShowStartupError(error.Message);
        }
        finally
        {
            GC.KeepAlive(headlessWake);
            Native.Stop();
        }
    }

    private static string[]? RunHeadlessLoop(ref int wakeQueued)
    {
        // Trim startup working set once the Win32 tray and Bluetooth worker are live.
        Native.TrimWorkingSet();

        // Drain any events queued during Native.Start.
        if (DrainHeadless(out var initialUiActions))
            return initialUiActions;

        while (Native.GetMessageW(out var msg, 0, 0, 0) > 0)
        {
            if (msg.Message == WmWake)
            {
                Interlocked.Exchange(ref wakeQueued, 0);
                if (DrainHeadless(out var uiActions))
                    return uiActions;
                continue;
            }

            Native.TranslateMessage(in msg);
            Native.DispatchMessageW(in msg);
        }

        return null;
    }

    private static bool DrainHeadless(out string[]? uiActions)
    {
        var drained = Native.Call<DrainResult>(new { action = "drain" });
        List<string>? pending = null;

        foreach (string action in drained.Actions)
        {
            switch (action)
            {
                case "quit":
                    uiActions = null;
                    return true;
                case "open_main":
                case "toggle":
                case "toggle_activate":
                case "context_menu":
                    pending ??= [];
                    pending.Add(action);
                    break;
            }
        }

        if (pending is not null)
        {
            uiActions = [.. pending];
            return true;
        }

        uiActions = null;
        return false;
    }

    internal static void LogCrash(string context, Exception ex)
    {
        try
        {
            var dir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "Headphone Control");
            Directory.CreateDirectory(dir);
            File.WriteAllText(
                Path.Combine(dir, "last-error.log"),
                $"{DateTime.Now:O} [{context}]\n{ex}\n");
        }
        catch
        {
            // Ignore logging failures during crash handling.
        }
    }
}

// Isolated in a separate non-inlined type so WinUI / WinRT assemblies are never loaded
// while the process is running in headless --background mode or exiting as a duplicate instance.
internal static class XamlHost
{
    [MethodImpl(MethodImplOptions.NoInlining)]
    internal static void Run(string[] initialActions)
    {
        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(p =>
        {
            var context = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
            SynchronizationContext.SetSynchronizationContext(context);
            new App(initialActions);
        });
    }
}
