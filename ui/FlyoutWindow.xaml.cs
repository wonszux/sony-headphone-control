// Compact Quick Settings-style tray flyout anchored to the taskbar notification area.
// Windowing, passive outside-click dismiss, and acrylic framing adapted from Sonago (MIT License). See NOTICE.

using CommunityToolkit.WinUI.Controls;
using Microsoft.UI;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.UI;
using VirtualKey = Windows.System.VirtualKey;

namespace HeadphoneControl;

public sealed partial class FlyoutWindow : Window
{
    private const int PanelWidth = 360;

    private readonly Action<string?> openMain;
    private readonly Action onCommandInvoked;
    private readonly nint hwnd;
    private readonly DispatcherQueueTimer dismissTimer;
    private readonly DispatcherQueueTimer ambientCommitTimer;

    private CompactBackdrop? compactBackdrop;
    private Snapshot? snapshot;
    private bool shown;
    private bool active;
    private bool watchingOutsideClicks;
    private bool exiting;
    private bool updatingUi;
    private int? pendingAmbientLevel;

    internal FlyoutWindow(Action<string?> openMain, Action onCommandInvoked)
    {
        this.openMain = openMain;
        this.onCommandInvoked = onCommandInvoked;
        updatingUi = true;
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

        ambientCommitTimer = DispatcherQueue.CreateTimer();
        ambientCommitTimer.Interval = TimeSpan.FromMilliseconds(200);
        ambientCommitTimer.IsRepeating = false;
        ambientCommitTimer.Tick += (_, _) => CommitAmbientLevel();
        updatingUi = false;
    }

    internal void ToggleFromTray(Snapshot state, bool activate)
    {
        if (shown)
            Hide();
        else
            Show(state, newAnchor: true, activate: activate);
    }

    internal void ShowFromApp()
    {
        var state = Native.Call<Snapshot>(new { action = "snapshot" });
        Show(state, newAnchor: true, activate: true);
    }

    internal void HideImmediately()
    {
        if (!shown)
            return;
        Hide();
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

    internal void ApplySnapshot(Snapshot state)
    {
        snapshot = state;
        ThemeHelper.Apply(Root, state.Preferences.Theme);
        if (!shown)
            return;

        UpdateControls(state);
        Resize();
    }

    internal void CloseForExit()
    {
        exiting = true;
        shown = false;
        StopWatchingOutsideClicks();
        dismissTimer.Stop();
        ambientCommitTimer.Stop();
        StopSlide();
        Close();
    }

    private void Show(Snapshot state, bool newAnchor, bool activate)
    {
        dismissTimer.Stop();
        var presenter = (OverlappedPresenter)AppWindow.Presenter;
        if (presenter.HasBorder)
        {
            presenter.SetBorderAndTitleBar(false, false);
            Native.ConfigurePanelFrame(hwnd);
            compactBackdrop = new CompactBackdrop(hwnd, CompactSurface);
            SystemBackdrop = compactBackdrop;
        }
        presenter.IsAlwaysOnTop = true;
        Root.IsHitTestVisible = true;
        shown = true;

        snapshot = state;
        ThemeHelper.Apply(Root, state.Preferences.Theme);
        UpdateControls(state);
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

    private void Hide()
    {
        if (!shown)
            return;

        shown = false;
        Root.IsHitTestVisible = false;
        StopWatchingOutsideClicks();
        dismissTimer.Stop();
        ambientCommitTimer.Stop();
        pendingAmbientLevel = null;
        SlideOut();
    }

    private void StopWatchingOutsideClicks()
    {
        if (watchingOutsideClicks)
        {
            watchingOutsideClicks = false;
            Native.Run(new { action = "watch_outside_clicks", watch = false });
        }
    }

    private void UpdateControls(Snapshot state)
    {
        updatingUi = true;
        try
        {
            ConnectionStatus.Text = state.ConnectionLabel;
            StatusDot.Fill = new SolidColorBrush(state.IsConnected
                ? Color.FromArgb(255, 16, 185, 129)
                : state.Connection is "connecting" or "reconnecting" or "searching"
                    ? Color.FromArgb(255, 245, 158, 11)
                    : Color.FromArgb(255, 138, 144, 158));

            if (state.Battery is { } battery)
            {
                BatteryBadge.Visibility = Visibility.Visible;
                BatteryIcon.Glyph = ThemeHelper.BatteryGlyph(battery);
                BatteryPercent.Text = $"{battery.Level}%";
                ChargingLabel.Visibility = battery.Charging == 1 ? Visibility.Visible : Visibility.Collapsed;
            }
            else
            {
                BatteryBadge.Visibility = Visibility.Collapsed;
            }

            ErrorNotice.Message = state.Error ?? "";
            ErrorNotice.IsOpen = !string.IsNullOrEmpty(state.Error);

            bool connected = state.IsConnected;
            ConnectedSection.Visibility = connected ? Visibility.Visible : Visibility.Collapsed;
            OfflineSection.Visibility = connected ? Visibility.Collapsed : Visibility.Visible;

            bool canDisconnect = state.Connection is "connected" or "connecting" or "reconnecting";
            FooterDisconnectButton.Visibility = canDisconnect ? Visibility.Visible : Visibility.Collapsed;
            FooterDisconnectButton.Content = connected ? "Disconnect" : "Cancel";

            if (connected)
            {
                bool activeControls = state.ActiveControls;
                if (state.Noise is { } noise)
                {
                    NoiseSegmented.IsEnabled = activeControls;
                    int idx = noise.Mode switch
                    {
                        "cancel" => 0,
                        "ambient" => 1,
                        "off" => 2,
                        _ => -1
                    };
                    if (NoiseSegmented.SelectedIndex != idx)
                        NoiseSegmented.SelectedIndex = idx;

                    bool showAmbientSlider = noise.Mode == "ambient" && !noise.AutoEnabled;
                    AmbientLevelRow.Visibility = showAmbientSlider ? Visibility.Visible : Visibility.Collapsed;
                    if (showAmbientSlider)
                    {
                        AmbientSlider.IsEnabled = activeControls;
                        int displayLevel = pendingAmbientLevel ?? Math.Clamp(noise.Level, 1, 20);
                        if ((int)AmbientSlider.Value != displayLevel)
                            AmbientSlider.Value = displayLevel;
                        AmbientLevelText.Text = $"{displayLevel} / 20";
                    }
                    else
                    {
                        pendingAmbientLevel = null;
                    }
                }
                else
                {
                    NoiseSegmented.IsEnabled = false;
                    AmbientLevelRow.Visibility = Visibility.Collapsed;
                }

                bool hasSpeak = state.Switches.TryGetValue("speak_to_chat", out bool speakOn);
                SpeakToggle.Visibility = hasSpeak ? Visibility.Visible : Visibility.Collapsed;
                if (hasSpeak)
                {
                    SpeakToggle.IsChecked = speakOn;
                    SpeakToggle.IsEnabled = activeControls;
                }

                bool hasVoiceFocus = state.Noise is { Mode: "ambient" };
                VoiceFocusToggle.Visibility = hasVoiceFocus ? Visibility.Visible : Visibility.Collapsed;
                if (hasVoiceFocus && state.Noise is { } n)
                {
                    VoiceFocusToggle.IsChecked = n.Voice;
                    VoiceFocusToggle.IsEnabled = activeControls;
                }

                QuickTogglesRow.Visibility = (hasSpeak || hasVoiceFocus) ? Visibility.Visible : Visibility.Collapsed;
                if (hasSpeak && !hasVoiceFocus)
                {
                    Grid.SetColumnSpan(SpeakToggle, 2);
                }
                else
                {
                    Grid.SetColumnSpan(SpeakToggle, 1);
                }
                if (!hasSpeak && hasVoiceFocus)
                {
                    Grid.SetColumn(VoiceFocusToggle, 0);
                    Grid.SetColumnSpan(VoiceFocusToggle, 2);
                }
                else
                {
                    Grid.SetColumn(VoiceFocusToggle, 1);
                    Grid.SetColumnSpan(VoiceFocusToggle, 1);
                }
            }
            else
            {
                bool working = state.Connection is "searching" or "connecting" or "closing";
                OfflineHint.Text = state.Headsets.Length == 0
                    ? "Pair your WH-1000XM6 in Windows Bluetooth settings, then refresh."
                    : state.Connection == "reconnecting"
                        ? "Waiting for WH-1000XM6 to reconnect automatically…"
                        : "Turn on your headphones and connect to adjust controls.";
                ConnectButton.Visibility = state.Headsets.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
                ConnectButton.IsEnabled = !working && state.Connection is "offline" or "reconnecting";
                ScanButton.IsEnabled = !working;
            }
        }
        finally
        {
            updatingUi = false;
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
        if (updatingUi || !shown || NoiseSegmented.SelectedItem is not SegmentedItem { Tag: string mode })
            return;

        Native.Run(new { action = "set_noise_mode", mode });
        onCommandInvoked();
    }

    private void OnAmbientSliderChanged(object sender, RangeBaseValueChangedEventArgs args)
    {
        if (updatingUi || !shown)
            return;

        int level = Math.Clamp((int)Math.Round(args.NewValue), 1, 20);
        pendingAmbientLevel = level;
        AmbientLevelText.Text = $"{level} / 20";
        ambientCommitTimer.Stop();
        ambientCommitTimer.Start();
    }

    private void OnAmbientSliderReleased(object sender, PointerRoutedEventArgs args)
    {
        if (pendingAmbientLevel.HasValue)
        {
            ambientCommitTimer.Stop();
            CommitAmbientLevel();
        }
    }

    private void CommitAmbientLevel()
    {
        if (pendingAmbientLevel is not int level)
            return;

        pendingAmbientLevel = null;
        Native.Run(new { action = "set_ambient_level", level });
        onCommandInvoked();
    }

    private void OnSpeakToggleClicked(object sender, RoutedEventArgs args)
    {
        if (updatingUi || !shown)
            return;
        Native.Run(new { action = "set_switch", setting = "speak_to_chat", enabled = SpeakToggle.IsChecked == true });
        onCommandInvoked();
    }

    private void OnVoiceFocusClicked(object sender, RoutedEventArgs args)
    {
        if (updatingUi || !shown)
            return;
        Native.Run(new { action = "set_focus_voice", enabled = VoiceFocusToggle.IsChecked == true });
        onCommandInvoked();
    }

    private void OnConnectClicked(object sender, RoutedEventArgs args)
    {
        if (snapshot is null || snapshot.Headsets.Length == 0)
            return;
        var preferred = snapshot.Preferences.PreferredHeadset;
        var target = snapshot.Headsets.FirstOrDefault(h => h.Address == preferred) ?? snapshot.Headsets[0];
        Native.Run(new { action = "connect", address = target.Address });
        onCommandInvoked();
    }

    private void OnScanClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "scan" });
        onCommandInvoked();
    }

    private void OnDisconnectClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "disconnect" });
        onCommandInvoked();
    }

    private void OnOpenAppClicked(object sender, RoutedEventArgs args) => openMain("overview");
    private void OnOpenSettingsClicked(object sender, RoutedEventArgs args) => openMain("settings");
}
