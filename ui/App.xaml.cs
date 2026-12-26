using System.Runtime;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace HeadphoneControl;

public sealed partial class App : Application
{
    private readonly Native.Wake wake;
    private readonly string[] initialActions;
    private DispatcherQueue? dispatcher;
    private DispatcherQueueTimer? ambientCommitTimer;
    private DispatcherQueueTimer? idleTrimTimer;
    private HeadphoneState? state;
    private MainWindow? mainWindow;
    private FlyoutWindow? flyoutWindow;
    private TrayMenuWindow? trayMenuWindow;
    private int pumpQueued;
    private volatile bool stopping;

    internal App(string[] initialActions)
    {
        this.initialActions = initialActions;
        InitializeComponent();
        wake = WakeDispatcher;
        UnhandledException += OnUnhandledException;
    }

    private void OnUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        Program.LogCrash("UnhandledException", e.Exception);
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        dispatcher = DispatcherQueue.GetForCurrentThread();

        ambientCommitTimer = dispatcher.CreateTimer();
        ambientCommitTimer.Interval = TimeSpan.FromMilliseconds(200);
        ambientCommitTimer.IsRepeating = false;
        ambientCommitTimer.Tick += (_, _) => state?.CommitPendingAmbientLevel();

        idleTrimTimer = dispatcher.CreateTimer();
        idleTrimTimer.Interval = TimeSpan.FromMilliseconds(400);
        idleTrimTimer.IsRepeating = false;
        idleTrimTimer.Tick += (_, _) => TrimMemoryIfIdle();

        try
        {
            state = new HeadphoneState(
                fetchSnapshot: () => Native.Call<Snapshot>(new { action = "snapshot" }),
                invokeCore: Native.Run,
                scheduleAmbientCommit: () =>
                {
                    ambientCommitTimer.Stop();
                    ambientCommitTimer.Start();
                },
                cancelAmbientCommit: () => ambientCommitTimer.Stop());

            Native.SetWake(wake);

            foreach (string action in initialActions)
                HandleAction(action);

            // Drain any events queued during the headless -> WinUI handoff.
            Pump();
        }
        catch (Exception error)
        {
            stopping = true;
            Program.LogCrash("OnLaunched", error);
            Native.ShowStartupError(error.Message);
            Shutdown();
        }
    }

    private HeadphoneState State => state ?? throw new InvalidOperationException("Application state is not initialized.");

    private bool AnyWindowVisible =>
        mainWindow is { IsVisible: true } ||
        flyoutWindow is { IsShown: true } ||
        trayMenuWindow is { IsShown: true };

    internal void OpenMainWindow(string? page = null)
    {
        if (stopping)
            return;

        idleTrimTimer?.Stop();
        flyoutWindow?.HideImmediately();
        trayMenuWindow?.Dismiss();

        mainWindow ??= new MainWindow(
            state: State,
            onPreviewFlyout: () => EnsureFlyout().ShowFromApp(),
            onQuitRequested: Shutdown,
            onHiddenToTray: ScheduleIdleTrim);

        State.Refresh();
        mainWindow.Present(page);
    }

    private FlyoutWindow EnsureFlyout()
    {
        idleTrimTimer?.Stop();
        return flyoutWindow ??= new FlyoutWindow(
            state: State,
            openMain: page => OpenMainWindow(page),
            onHidden: ScheduleIdleTrim);
    }

    private void ScheduleIdleTrim()
    {
        if (stopping || AnyWindowVisible)
            return;

        idleTrimTimer?.Stop();
        idleTrimTimer?.Start();
    }

    private void TrimMemoryIfIdle()
    {
        if (stopping || AnyWindowVisible)
            return;

        GCSettings.LargeObjectHeapCompactionMode = GCLargeObjectHeapCompactionMode.CompactOnce;
        GC.Collect(GC.MaxGeneration, GCCollectionMode.Aggressive, blocking: true, compacting: true);
        GC.WaitForPendingFinalizers();
        GC.Collect(GC.MaxGeneration, GCCollectionMode.Aggressive, blocking: true, compacting: true);
        Native.TrimWorkingSet();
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
        if (stopping || state is null)
            return;

        try
        {
            var drained = Native.Call<DrainResult>(new { action = "drain" });

            if (drained.StateChanged && AnyWindowVisible)
                state.Refresh();

            foreach (string action in drained.Actions)
            {
                if (HandleAction(action))
                    return;
            }
        }
        catch (Exception ex)
        {
            Program.LogCrash("Pump", ex);
        }
    }

    private bool HandleAction(string action)
    {
        switch (action)
        {
            case "toggle":
            case "toggle_activate":
                trayMenuWindow?.Dismiss();
                if (flyoutWindow is { IsShown: true })
                {
                    flyoutWindow.HideImmediately();
                }
                else
                {
                    State.Refresh();
                    EnsureFlyout().ToggleFromTray(activate: action == "toggle_activate");
                }
                return false;
            case "outside_click":
                flyoutWindow?.DismissPassivePanel();
                return false;
            case "context_menu":
                flyoutWindow?.DismissPassivePanel();
                idleTrimTimer?.Stop();
                State.Refresh();
                trayMenuWindow ??= new TrayMenuWindow(
                    state: State,
                    openMain: page => OpenMainWindow(page),
                    requestExit: Shutdown,
                    onHidden: ScheduleIdleTrim);
                trayMenuWindow.ShowAtTray();
                return false;
            case "open_main":
                OpenMainWindow();
                return false;
            case "layout_changed":
                trayMenuWindow?.Dismiss();
                flyoutWindow?.OnDesktopLayoutChanged();
                return false;
            case "quit":
                Shutdown();
                return true;
            default:
                return false;
        }
    }

    internal void Shutdown()
    {
        if (stopping)
            return;

        stopping = true;
        ambientCommitTimer?.Stop();
        idleTrimTimer?.Stop();
        flyoutWindow?.CloseForExit();
        flyoutWindow = null;
        trayMenuWindow?.CloseForExit();
        trayMenuWindow = null;
        mainWindow?.CloseForExit();
        mainWindow = null;
        Native.Stop();
        Exit();
    }
}
