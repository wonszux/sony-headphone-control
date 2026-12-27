using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;

namespace HeadphoneControl;

public sealed partial class App : Application
{
    private static readonly TimeSpan FrontendIdleDelay = TimeSpan.FromSeconds(2);

    private readonly UiClient client = new();
    private readonly Queue<string> actions = new();
    private DispatcherQueueTimer? ambientCommitTimer;
    private DispatcherQueueTimer? retireTimer;
    private HeadphoneState? state;
    private MainWindow? mainWindow;
    private FlyoutWindow? flyoutWindow;
    private TrayMenuWindow? trayMenuWindow;
    private MainWindowPlacement? placement;
    private long actionVersion;
    private bool processingActions;
    private bool retiring;
    private bool stopping;

    internal App()
    {
        InitializeComponent();
        UnhandledException += (_, args) => Program.LogCrash("UnhandledException", args.Exception);
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        var dispatcher = DispatcherQueue.GetForCurrentThread();
        ambientCommitTimer = dispatcher.CreateTimer();
        ambientCommitTimer.Interval = TimeSpan.FromMilliseconds(200);
        ambientCommitTimer.IsRepeating = false;
        ambientCommitTimer.Tick += (_, _) => state?.CommitPendingAmbientLevel();

        retireTimer = dispatcher.CreateTimer();
        retireTimer.Interval = FrontendIdleDelay;
        retireTimer.IsRepeating = false;
        retireTimer.Tick += async (_, _) => await RetireIfIdleAsync();

        client.Start(dispatcher, OnTrayUpdate, OnTrayDisconnected, ScheduleRetirement);
    }

    private HeadphoneState State => state ??= new HeadphoneState(
        fetchSnapshot: () => client.CurrentSnapshot
            ?? throw new InvalidOperationException("The tray has not supplied headphone state."),
        invokeCore: client.RunAsync,
        scheduleAmbientCommit: () =>
        {
            ambientCommitTimer!.Stop();
            ambientCommitTimer.Start();
        },
        cancelAmbientCommit: () => ambientCommitTimer!.Stop(),
        onUnexpectedError: ex => Program.LogCrash("Core command", ex));

    private bool AnyWindowVisible =>
        mainWindow is { IsVisible: true } ||
        flyoutWindow is { IsShown: true } ||
        trayMenuWindow is { IsShown: true };

    private void OnTrayUpdate(UiMessage message)
    {
        if (stopping)
            return;

        actionVersion = message.ActionVersion;
        placement = message.Placement ?? placement;
        if (client.CurrentSnapshot is { } snapshot)
            state?.Apply(snapshot);

        if (message.Actions is { Length: > 0 } batch)
        {
            foreach (string action in batch)
                actions.Enqueue(action);
            _ = ProcessActionsAsync();
        }
    }

    private void OpenMainWindow(string? page = null)
    {
        if (stopping)
            return;

        retireTimer?.Stop();
        flyoutWindow?.HideImmediately();
        trayMenuWindow?.Dismiss();

        mainWindow ??= new MainWindow(
            state: State,
            onPreviewFlyout: () =>
            {
                actions.Enqueue("preview_flyout");
                _ = ProcessActionsAsync();
            },
            onQuitRequested: client.Quit,
            onHiddenToTray: ScheduleRetirement,
            placement: placement);

        State.Refresh();
        mainWindow.Present(page);
    }

    private FlyoutWindow EnsureFlyout() => flyoutWindow ??= new FlyoutWindow(
        state: State, client: client, openMain: OpenMainWindow, onHidden: ScheduleRetirement);

    private async Task ProcessActionsAsync()
    {
        if (stopping || processingActions)
            return;

        processingActions = true;
        retireTimer?.Stop();
        try
        {
            while (!stopping && actions.TryDequeue(out string? action))
            {
                try { await HandleActionAsync(action); }
                catch (InvalidOperationException error)
                {
                    if (!stopping)
                        Program.LogCrash("Tray action", error);
                }
            }
        }
        finally
        {
            processingActions = false;
            ScheduleRetirement();
        }
    }

    private async Task HandleActionAsync(string action)
    {
        switch (action)
        {
            case "toggle":
            case "toggle_activate":
                trayMenuWindow?.Dismiss();
                if (flyoutWindow is not { IsShown: true })
                    State.Refresh();
                await EnsureFlyout().ToggleFromTrayAsync(activate: action == "toggle_activate");
                break;
            case "preview_flyout":
                State.Refresh();
                await EnsureFlyout().ShowFromAppAsync();
                break;
            case "outside_click":
                flyoutWindow?.DismissPassivePanel();
                break;
            case "context_menu":
                flyoutWindow?.DismissPassivePanel();
                State.Refresh();
                trayMenuWindow ??= new TrayMenuWindow(
                    state: State, client: client, openMain: OpenMainWindow,
                    requestExit: client.Quit, onHidden: ScheduleRetirement);
                await trayMenuWindow.ShowAtTrayAsync();
                break;
            case "open_main":
                OpenMainWindow();
                break;
            case "layout_changed":
                trayMenuWindow?.Dismiss();
                flyoutWindow?.OnDesktopLayoutChanged();
                break;
        }
    }

    private void ScheduleRetirement()
    {
        if (stopping || retiring || processingActions || AnyWindowVisible || client.HasPendingRequests)
            return;

        retireTimer?.Stop();
        retireTimer?.Start();
    }

    private async Task RetireIfIdleAsync()
    {
        if (stopping || retiring || processingActions || AnyWindowVisible || client.HasPendingRequests)
            return;

        retiring = true;
        try
        {
            if (await client.RetireAsync(actionVersion, mainWindow?.CapturePlacement()))
                CloseFrontend();
        }
        catch (InvalidOperationException error)
        {
            if (!stopping)
                Program.LogCrash("Retire frontend", error);
            CloseFrontend();
        }
        finally
        {
            retiring = false;
            ScheduleRetirement();
        }
    }

    private void OnTrayDisconnected(Exception? error)
    {
        if (!stopping && error is not null)
            Program.LogCrash("Tray connection", error);
        CloseFrontend();
    }

    private void CloseFrontend()
    {
        if (stopping)
            return;

        stopping = true;
        ambientCommitTimer?.Stop();
        retireTimer?.Stop();
        state?.Dispose();
        client.Close();
        flyoutWindow?.CloseForExit();
        trayMenuWindow?.CloseForExit();
        mainWindow?.CloseForExit();
        Exit();
    }
}
