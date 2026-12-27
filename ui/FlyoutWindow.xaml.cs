// Compact Quick Settings-style tray flyout anchored to the taskbar notification area.
// Windowing, passive outside-click dismiss, and acrylic framing adapted from Sonago (MIT License). See NOTICE.

using System.ComponentModel;
using CommunityToolkit.WinUI.Controls;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using VirtualKey = Windows.System.VirtualKey;

namespace HeadphoneControl;

public sealed partial class FlyoutWindow : Window
{
    private const int PanelWidth = 360;

    public HeadphoneState State { get; }

    private readonly Action<string?> openMain;
    private readonly Action onHidden;
    private readonly UiClient client;
    private readonly nint hwnd;
    private readonly DispatcherQueueTimer dismissTimer;

    private bool shown;
    private bool active;
    private bool watchingOutsideClicks;
    private bool exiting;
    private int showVersion;
    private bool resizeQueued;

    internal bool IsShown => shown;

    internal FlyoutWindow(HeadphoneState state, UiClient client, Action<string?> openMain, Action onHidden)
    {
        State = state;
        this.client = client;
        this.openMain = openMain;
        this.onHidden = onHidden;
        InitializeComponent();

        hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "app.ico"));
        var presenter = OverlappedPresenter.CreateForContextMenu();
        AppWindow.SetPresenter(presenter);
        AppWindow.IsShownInSwitchers = false;
        WindowInterop.DisableWindowTransitions(hwnd);
        AppWindow.Closing += OnClosing;
        Activated += OnActivated;

        var escape = new KeyboardAccelerator { Key = VirtualKey.Escape };
        escape.Invoked += OnEscape;
        Root.KeyboardAccelerators.Add(escape);

        dismissTimer = DispatcherQueue.CreateTimer();
        dismissTimer.Interval = TimeSpan.FromMilliseconds(180);
        dismissTimer.IsRepeating = false;
        dismissTimer.Tick += async (_, _) => await DismissIfInactiveAsync();

        State.PropertyChanged += OnStatePropertyChanged;
        ThemeHelper.Apply(Root, State.Theme);
        SyncQuickToggleColumns();
    }

    internal async Task ToggleFromTrayAsync(bool activate)
    {
        if (shown)
            Hide();
        else
            await ShowAsync(activate);
    }

    internal Task ShowFromAppAsync() => ShowAsync(activate: true);

    internal void HideImmediately()
    {
        if (shown)
            Hide(animate: false);
        else if (AppWindow.IsVisible)
            FinishSlide();
    }

    internal void DismissPassivePanel()
    {
        if (watchingOutsideClicks)
            Hide();
    }

    internal void OnDesktopLayoutChanged() => QueueResize();

    internal void CloseForExit()
    {
        if (exiting)
            return;

        exiting = true;
        shown = false;
        StopWatchingOutsideClicks();
        dismissTimer.Stop();
        animator.Stop();
        State.PropertyChanged -= OnStatePropertyChanged;
        AppWindow.Closing -= OnClosing;
        Activated -= OnActivated;
        SystemBackdrop = null;
        Close();
    }

    private void OnStatePropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (exiting)
            return;

        if (e.PropertyName == nameof(HeadphoneState.Theme))
            ThemeHelper.Apply(Root, State.Theme);

        if (e.PropertyName is nameof(HeadphoneState.HasSpeakToChat) or nameof(HeadphoneState.IsAmbientMode))
            SyncQuickToggleColumns();

        if (shown && e.PropertyName is nameof(HeadphoneState.IsConnected)
            or nameof(HeadphoneState.HasError)
            or nameof(HeadphoneState.ErrorMessage)
            or nameof(HeadphoneState.ShowAmbientSlider)
            or nameof(HeadphoneState.HasFlyoutQuickToggles)
            or nameof(HeadphoneState.CanDisconnect)
            or nameof(HeadphoneState.HasHeadsets)
            or nameof(HeadphoneState.OfflineHint))
        {
            QueueResize();
        }
    }

    private void QueueResize()
    {
        if (resizeQueued || exiting || !shown || !AppWindow.IsVisible)
            return;

        resizeQueued = true;
        DispatcherQueue.TryEnqueue(() =>
        {
            resizeQueued = false;
            if (exiting || !shown)
                return;
            _ = RunIpcAsync("Flyout placement", () => ResizeAsync());
        });
    }

    private void SyncQuickToggleColumns()
    {
        bool hasSpeak = State.HasSpeakToChat;
        bool hasVoice = State.IsAmbientMode;
        Grid.SetColumnSpan(SpeakToggle, hasSpeak && !hasVoice ? 2 : 1);
        Grid.SetColumn(VoiceFocusToggle, !hasSpeak && hasVoice ? 0 : 1);
        Grid.SetColumnSpan(VoiceFocusToggle, !hasSpeak && hasVoice ? 2 : 1);
    }

    private async Task ShowAsync(bool activate)
    {
        if (exiting)
            return;

        int version = ++showVersion;
        dismissTimer.Stop();

        var presenter = (OverlappedPresenter)AppWindow.Presenter;
        if (presenter.HasBorder)
        {
            presenter.SetBorderAndTitleBar(false, false);
            WindowInterop.ConfigurePanelFrame(hwnd);
        }
        SystemBackdrop ??= new CompactBackdrop(hwnd, CompactSurface);
        presenter.IsAlwaysOnTop = true;
        Root.IsHitTestVisible = true;
        shown = true;

        ThemeHelper.Apply(Root, State.Theme);
        Bindings.Update();
        SyncQuickToggleColumns();
        try
        {
            await ResizeAsync(newAnchor: true, slideIn: true);
            if (exiting || !shown || version != showVersion)
                return;

            if (!activate)
            {
                watchingOutsideClicks = await client.CallAsync<bool>(new { action = "watch_outside_clicks", watch = true });
                if (exiting || !shown || version != showVersion)
                {
                    StopWatchingOutsideClicks();
                    return;
                }
            }

            if (watchingOutsideClicks && !activate)
                AppWindow.Show(activateWindow: false);
            else
            {
                StopWatchingOutsideClicks();
                Activate();
            }
        }
        catch (InvalidOperationException)
        {
            if (!exiting && version == showVersion)
                Hide(animate: false);
            throw;
        }

        DispatcherQueue.TryEnqueue(() =>
        {
            if (shown && !watchingOutsideClicks)
                SettingsButton.Focus(FocusState.Programmatic);
        });
    }

    private void Hide() => Hide(animate: true);

    private void Hide(bool animate)
    {
        if (!shown)
            return;

        shown = false;
        ++showVersion;
        Root.IsHitTestVisible = false;
        StopWatchingOutsideClicks();
        dismissTimer.Stop();
        State.CancelPendingAmbient();
        if (animate)
            SlideOut();
        else
            FinishSlide();
    }

    private void OnHiddenComplete()
    {
        if (shown || exiting)
            return;

        onHidden();
    }

    private void StopWatchingOutsideClicks()
    {
        if (watchingOutsideClicks)
        {
            watchingOutsideClicks = false;
            client.Post(new { action = "watch_outside_clicks", watch = false });
        }
    }

    private void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (exiting)
            return;
        args.Cancel = true;
        DispatcherQueue.TryEnqueue(Hide);
    }

    private void OnActivated(object sender, WindowActivatedEventArgs e)
    {
        active = e.WindowActivationState != WindowActivationState.Deactivated;
        if (active)
        {
            StopWatchingOutsideClicks();
            dismissTimer.Stop();
        }
        else if (shown)
        {
            int version = showVersion;
            _ = RunIpcAsync("Flyout activation", async () =>
            {
                bool overTray = await client.CallAsync<bool>(new { action = "pointer_over_tray", require_press = false });
                if (exiting || !shown || active || version != showVersion)
                    return;
                if (overTray)
                    dismissTimer.Start();
                else
                    await DismissIfInactiveAsync();
            });
        }
    }

    private Task DismissIfInactiveAsync()
    {
        if (exiting || !shown || active || watchingOutsideClicks)
            return Task.CompletedTask;

        int version = showVersion;
        return RunIpcAsync("Flyout dismissal", async () =>
        {
            bool keepOpen = WindowInterop.OwnsForegroundWindow(hwnd) ||
                await client.CallAsync<bool>(new { action = "pointer_over_tray", require_press = true });
            if (exiting || !shown || active || watchingOutsideClicks || version != showVersion)
                return;
            if (keepOpen)
                dismissTimer.Start();
            else
                Hide();
        });
    }

    private async Task RunIpcAsync(string context, Func<Task> operation)
    {
        try
        {
            await operation();
        }
        catch (InvalidOperationException error)
        {
            if (!exiting)
                Program.LogCrash(context, error);
        }
    }

    private void OnEscape(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (!shown)
            return;
        args.Handled = true;
        Hide();
        client.Post(new { action = "focus_tray" });
    }

    private void OnNoiseModeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (!shown || !Root.IsLoaded || NoiseSegmented.SelectedItem is not SegmentedItem { Tag: string raw } ||
            !Enum.TryParse<NoiseMode>(raw, ignoreCase: true, out var mode))
            return;
        State.SetNoiseMode(mode);
    }

    private void OnAmbientSliderChanged(object sender, RangeBaseValueChangedEventArgs args)
    {
        if (!shown || !Root.IsLoaded)
            return;
        State.PreviewAmbientLevel((int)Math.Round(args.NewValue));
    }

    private void OnAmbientSliderReleased(object sender, PointerRoutedEventArgs args) =>
        State.CommitPendingAmbientLevel();

    private void OnSpeakToggleClicked(object sender, RoutedEventArgs args)
    {
        if (shown)
            State.SetSwitch("speak_to_chat", SpeakToggle.IsChecked == true);
    }

    private void OnVoiceFocusClicked(object sender, RoutedEventArgs args)
    {
        if (shown)
            State.SetFocusVoice(VoiceFocusToggle.IsChecked == true);
    }

    private void OnConnectClicked(object sender, RoutedEventArgs args) => State.Connect();
    private void OnScanClicked(object sender, RoutedEventArgs args) => State.Scan();
    private void OnDisconnectClicked(object sender, RoutedEventArgs args) => State.Disconnect();
    private void OnOpenAppClicked(object sender, RoutedEventArgs args) => openMain("overview");
    private void OnOpenSettingsClicked(object sender, RoutedEventArgs args) => openMain("settings");
}
