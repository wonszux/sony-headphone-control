// The tray and the disposable WinUI frontend each have their own STA.

using System.Runtime.CompilerServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace HeadphoneControl;

internal static class Program
{
    private const uint WmWake = 0x8010; // WM_APP + 16
    internal const string FrontendArgument = "--frontend";

    [STAThread]
    private static void Main(string[] args)
    {
        if (args is [FrontendArgument])
        {
            if (Console.IsInputRedirected && Console.IsOutputRedirected)
                XamlHost.Run();
            return;
        }

        bool background = args.Any(a => string.Equals(a, "--background", StringComparison.OrdinalIgnoreCase));
        uint mainThreadId = Native.GetCurrentThreadId();
        int wakeQueued = 0;

        Native.Wake wake = () =>
        {
            if (Interlocked.Exchange(ref wakeQueued, 1) == 0 &&
                !Native.PostThreadMessageW(mainThreadId, WmWake, 0, 0))
                Interlocked.Exchange(ref wakeQueued, 0);
        };

        try
        {
            if (!Native.Start(wake))
                return; // Another instance is already running and has been signaled.

            using var tray = new TrayHost(mainThreadId);
            if (background)
                Native.TrimWorkingSet();
            else
                tray.OpenMainWindow();

            if (tray.Drain())
                RunTrayLoop(tray, ref wakeQueued);
        }
        catch (Exception error)
        {
            LogCrash("Startup", error);
            Native.ShowStartupError(error.Message);
        }
        finally
        {
            Native.Stop();
            GC.KeepAlive(wake);
        }
    }

    private static void RunTrayLoop(TrayHost tray, ref int wakeQueued)
    {
        while (Native.GetMessageW(out var msg, 0, 0, 0) > 0)
        {
            if (msg.Message == WmWake)
            {
                Interlocked.Exchange(ref wakeQueued, 0);
                if (!tray.Drain())
                    break;
            }
            else if (msg.Message == TrayHost.Message)
            {
                if (!tray.HandleFrontend())
                    break;
            }
            else
            {
                Native.TranslateMessage(in msg);
                Native.DispatchMessageW(in msg);
            }
        }
    }

    internal static void LogCrash(string context, Exception ex)
    {
        try
        {
            var dir = Path.Combine(
                Environment.GetEnvironmentVariable("LOCALAPPDATA")
                    ?? Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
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

// Keep WinUI / WinRT references out of the tray entry point's compiled method.
internal static class XamlHost
{
    [MethodImpl(MethodImplOptions.NoInlining)]
    internal static void Run()
    {
        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(p =>
        {
            var context = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
            SynchronizationContext.SetSynchronizationContext(context);
            _ = new App();
        });
    }
}
