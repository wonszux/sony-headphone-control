// Compact Quick Settings-style tray flyout anchored to the taskbar notification area.
// Detaches Acrylic immediately on hide to release DComp/backdrop resources while avoiding
// WinUI Window recreation leaks.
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
    private readonly nint hwnd;
    private readonly DispatcherQueueTimer dismissTimer;

    private CompactBackdrop? compactBackdrop;
    private bool shown;
    private bool active;
    private bool watchingOutsideClicks;
    private bool exiting;

    internal bool IsShown => shown;

    internal FlyoutWindow(HeadphoneState state, Action<string?> openMain, Action onHidden)
    {
        State = state;
        this.openMain = openMain;
        this.onHidden = onHidden;
        InitializeComponent();

        hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "app.ico"));
        var presenter = OverlappedPresenter.CreateForContextMenu();
        AppWindow.SetPresenter(presenter);
        AppWindow.IsShownInSwitchers = false;
        Native.DisableWindowTransitions(hwnd);
        AppWindow.Closing += OnClosing;
        Activated += OnActivated;

        var escape = new KeyboardAccelerator { Key = VirtualKey.Escape };
        escape.Invoked += OnEscape;
        Root.KeyboardAccelerators.Add(escape);

        dismissTimer = DispatcherQueue.CreateTimer();
        dismissTimer.Interval = TimeSpan.FromMilliseconds(180);
        dismissTimer.IsRepeating = false;
        dismissTimer.Tick += (_, _) => DismissIfInactive();

        State.PropertyChanged += OnStatePropertyChanged;
        ThemeHelper.Apply(Root, State.Theme);
        SyncQuickToggleColumns();
    }

    internal void ToggleFromTray(bool activate)
    {
        if (shown)
            Hide();
        else
            Show(newAnchor: true, activate: activate);
    }

    internal void ShowFromApp()
    {
        State.Refresh();
        Show(newAnchor: true, activate: true);
    }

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

    internal void OnDesktopLayoutChanged()
    {
        if (shown)
            Resize();
    }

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
        compactBackdrop = null;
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
            Resize();
        }
    }

    private void SyncQuickToggleColumns()
    {
        bool hasSpeak = State.HasSpeakToChat;
        bool hasVoice = State.IsAmbientMode;
        Grid.SetColumnSpan(SpeakToggle, hasSpeak && !hasVoice ? 2 : 1);
        Grid.SetColumn(VoiceFocusToggle, !hasSpeak && hasVoice ? 0 : 1);
        Grid.SetColumnSpan(VoiceFocusToggle, !hasSpeak && hasVoice ? 2 : 1);
    }

    private void Show(bool newAnchor, bool activate)
    {
        if (exiting)
            return;

        dismissTimer.Stop();

        var presenter = (OverlappedPresenter)AppWindow.Presenter;
        if (presenter.HasBorder)
        {
            presenter.SetBorderAndTitleBar(false, false);
            Native.ConfigurePanelFrame(hwnd);
        }
        if (compactBackdrop is null)
        {
            compactBackdrop = new CompactBackdrop(hwnd, CompactSurface);
            SystemBackdrop = compactBackdrop;
        }
        presenter.IsAlwaysOnTop = true;
        Root.IsHitTestVisible = true;
        shown = true;

        ThemeHelper.Apply(Root, State.Theme);
        Bindings.Update();
        SyncQuickToggleColumns();
        Resize(newAnchor, slideIn: newAnchor);

        if (!activate && Native.Call<bool>(new { action = "watch_outside_clicks", watch = true }))
        {
            watchingOutsideClicks = true;
            AppWindow.Show(activateWindow: false);
        }
        else
        {
            StopWatchingOutsideClicks();
            Activate();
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
            Native.Run(new { action = "watch_outside_clicks", watch = false });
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
            if (Native.Call<bool>(new { action = "pointer_over_tray", require_press = false }))
                dismissTimer.Start();
            else
                DispatcherQueue.TryEnqueue(DismissIfInactive);
        }
    }

    private void DismissIfInactive()
    {
        if (shown && !active && !watchingOutsideClicks)
        {
            if (Native.OwnsForegroundWindow(hwnd) ||
                Native.Call<bool>(new { action = "pointer_over_tray", require_press = true }))
                dismissTimer.Start();
            else
                Hide();
        }
    }

    private void OnEscape(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (!shown)
            return;
        args.Handled = true;
        Hide();
        Native.Run(new { action = "focus_tray" });
    }

    private void OnNoiseModeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (!shown || !Root.IsLoaded || NoiseSegmented.SelectedItem is not SegmentedItem { Tag: string mode })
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
