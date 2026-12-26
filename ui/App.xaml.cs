using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace HeadphoneControl;

public sealed partial class App : Application
{
    private readonly Native.Wake wake;
    private DispatcherQueue? dispatcher;
    private AppNotifications? notifications;
    private MainWindow? mainWindow;
    private FlyoutWindow? flyoutWindow;
    private TrayMenuWindow? trayMenuWindow;
    private Snapshot? currentSnapshot;
    private int pumpQueued;
    private volatile bool stopping;
    private bool started;

    public App()
    {
        InitializeComponent();
        wake = WakeDispatcher;
        UnhandledException += OnUnhandledException;
    }

    private void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        try
        {
            var dir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "Headphone Control");
            Directory.CreateDirectory(dir);
            File.WriteAllText(
                Path.Combine(dir, "last-error.log"),
                $"{DateTime.Now:O}\n{e.Message}\n{e.Exception}\n");
        }
        catch
        {
            // Ignore logging failures during crash handling.
        }
    }

    internal Snapshot CurrentSnapshot => currentSnapshot ??= Native.Call<Snapshot>(new { action = "snapshot" });

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        dispatcher = DispatcherQueue.GetForCurrentThread();
        try
        {
            if (!Native.Start(wake))
            {
                Shutdown();
                return;
            }
            started = true;
            notifications = new AppNotifications(dispatcher, () => OpenMainWindow());
            notifications.Register();
            currentSnapshot = Native.Call<Snapshot>(new { action = "snapshot" });

            bool background = Environment.GetCommandLineArgs()
                .Any(arg => string.Equals(arg, "--background", StringComparison.OrdinalIgnoreCase));
            if (!background)
            {
                OpenMainWindow();
            }
        }
        catch (Exception error)
        {
            stopping = true;
            Native.ShowStartupError(error.Message);
            Shutdown();
        }
    }

    private FlyoutWindow Flyout => flyoutWindow ??= new FlyoutWindow(
        openMain: page => OpenMainWindow(page),
        onCommandInvoked: RefreshAll);

    internal void OpenMainWindow(string? page = null)
    {
        if (stopping)
            return;

        flyoutWindow?.HideImmediately();
        trayMenuWindow?.Dismiss();

        if (mainWindow is null)
        {
            mainWindow = new MainWindow(
                getSnapshot: () => CurrentSnapshot,
                onCommandInvoked: RefreshAll,
                onPreviewFlyout: () => Flyout.ShowFromApp(),
                onQuitRequested: Shutdown);
        }

        mainWindow.Present(CurrentSnapshot, page);
    }

    internal void RefreshAll()
    {
        if (!started || stopping)
            return;

        currentSnapshot = Native.Call<Snapshot>(new { action = "snapshot" });
        flyoutWindow?.ApplySnapshot(currentSnapshot);
        trayMenuWindow?.ApplySnapshot(currentSnapshot);
        mainWindow?.ApplySnapshot(currentSnapshot);
    }

    private void WakeDispatcher()
    {
        if (stopping || Interlocked.Exchange(ref pumpQueued, 1) != 0)
            return;

        if (dispatcher?.TryEnqueue(Pump) != true)
            Interlocked.Exchange(ref pumpQueued, 0);
    }

    private void Pump()
    {
        Interlocked.Exchange(ref pumpQueued, 0);
        if (!started || stopping)
            return;

        try
        {
            var drained = Native.Call<DrainResult>(new { action = "drain" });

            foreach (var note in drained.Notifications)
            {
                notifications?.Show(note.Title, note.Body, note.Sound);
            }

            if (drained.StateChanged)
            {
                RefreshAll();
            }

            foreach (string action in drained.Actions)
            {
                switch (action)
                {
                    case "toggle":
                    case "toggle_activate":
                        trayMenuWindow?.Dismiss();
                        Flyout.ToggleFromTray(CurrentSnapshot, activate: action == "toggle_activate");
                        break;
                    case "outside_click":
                        flyoutWindow?.DismissPassivePanel();
                        break;
                    case "context_menu":
                        flyoutWindow?.DismissPassivePanel();
                        trayMenuWindow ??= new TrayMenuWindow(
                            openMain: page => OpenMainWindow(page),
                            onCommandInvoked: RefreshAll,
                            requestExit: Shutdown);
                        trayMenuWindow.ShowAtTray(CurrentSnapshot);
                        break;
                    case "open_main":
                        OpenMainWindow();
                        break;
                    case "layout_changed":
                        trayMenuWindow?.Dismiss();
                        flyoutWindow?.OnDesktopLayoutChanged();
                        break;
                    case "quit":
                        Shutdown();
                        return;
                }
            }
        }
        catch (Exception ex)
        {
            LogError("Pump", ex);
            throw;
        }
    }

    private static void LogError(string context, Exception ex)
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
            // Ignore logging failures.
        }
    }

    internal void Shutdown()
    {
        if (stopping)
            return;

        stopping = true;
        notifications?.Unregister();
        flyoutWindow?.CloseForExit();
        trayMenuWindow?.CloseForExit();
        mainWindow?.CloseForExit();
        if (started)
        {
            Native.Stop();
            started = false;
        }
        Exit();
    }
}
