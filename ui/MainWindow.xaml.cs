using HeadphoneControl.Pages;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics;
using Windows.UI;

namespace HeadphoneControl;

public sealed partial class MainWindow : Window
{
    private readonly Func<Snapshot> getSnapshot;
    private readonly Action onCommandInvoked;
    private readonly Action onPreviewFlyout;
    private readonly Action onQuitRequested;
    private readonly nint hwnd;

    private OverviewPage? overviewPage;
    private SoundPage? soundPage;
    private DevicesPage? devicesPage;
    private SettingsPage? settingsPage;

    private string currentPage = "overview";
    private Snapshot? snapshot;
    private bool exiting;
    private bool sizedOnce;

    internal MainWindow(
        Func<Snapshot> getSnapshot,
        Action onCommandInvoked,
        Action onPreviewFlyout,
        Action onQuitRequested)
    {
        this.getSnapshot = getSnapshot;
        this.onCommandInvoked = onCommandInvoked;
        this.onPreviewFlyout = onPreviewFlyout;
        this.onQuitRequested = onQuitRequested;

        InitializeComponent();

        hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "app.ico"));

        if (MicaController.IsSupported())
            SystemBackdrop = new MicaBackdrop { Kind = MicaKind.Base };
        else if (DesktopAcrylicController.IsSupported())
            SystemBackdrop = new DesktopAcrylicBackdrop();

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);

        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.PreferredMinimumWidth = 640;
            presenter.PreferredMinimumHeight = 480;
        }

        Root.ActualThemeChanged += (_, _) => ThemeHelper.SyncTitleBar(AppWindow.TitleBar, Root.ActualTheme);
        AppWindow.Closing += OnClosing;
        AppWindow.Changed += OnWindowChanged;

        NavView.SelectedItem = NavView.MenuItems[0];
    }

    internal void Present(Snapshot state, string? page = null)
    {
        if (!sizedOnce)
        {
            sizedOnce = true;
            double scale = Math.Max(96u, Native.GetDpiForWindow(hwnd)) / 96d;
            int w = (int)Math.Round(860 * scale);
            int h = (int)Math.Round(660 * scale);
            var display = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary);
            var work = display.WorkArea;
            int x = work.X + Math.Max(0, (work.Width - w) / 2);
            int y = work.Y + Math.Max(0, (work.Height - h) / 2);
            AppWindow.MoveAndResize(new RectInt32(x, y, w, h));
        }

        ApplySnapshot(state);

        if (!string.IsNullOrEmpty(page) && page != currentPage)
        {
            SelectNavItem(page);
            ShowPage(page);
        }

        AppWindow.Show();
        Activate();
        Native.BringToFront(hwnd);
        ThemeHelper.SyncTitleBar(AppWindow.TitleBar, Root.ActualTheme);
    }

    internal void ApplySnapshot(Snapshot state)
    {
        snapshot = state;
        ThemeHelper.Apply(Root, state.Preferences.Theme, AppWindow.TitleBar);

        HeaderStatusText.Text = state.ConnectionLabel;
        HeaderStatusDot.Fill = new SolidColorBrush(state.IsConnected
            ? Color.FromArgb(255, 16, 185, 129)
            : state.Connection is "connecting" or "reconnecting" or "searching"
                ? Color.FromArgb(255, 245, 158, 11)
                : Color.FromArgb(255, 138, 144, 158));

        bool hasFirmware = state.IsConnected && !string.IsNullOrWhiteSpace(state.Firmware);
        FirmwareText.Text = hasFirmware ? $"Firmware {state.Firmware}" : "";
        FirmwareText.Visibility = hasFirmware ? Visibility.Visible : Visibility.Collapsed;

        if (state.Battery is { } battery)
        {
            HeaderBatteryPanel.Visibility = Visibility.Visible;
            HeaderBatteryIcon.Glyph = ThemeHelper.BatteryGlyph(battery);
            HeaderBatteryText.Text = $"{battery.Level}%";
            HeaderChargingText.Visibility = battery.Charging == 1 ? Visibility.Visible : Visibility.Collapsed;
        }
        else
        {
            HeaderBatteryPanel.Visibility = Visibility.Collapsed;
        }

        bool canDisconnect = state.Connection is "connected" or "connecting" or "reconnecting";
        HeaderDisconnectButton.Visibility = canDisconnect ? Visibility.Visible : Visibility.Collapsed;
        HeaderDisconnectButton.Content = state.IsConnected ? "Disconnect" : "Cancel";

        GlobalErrorBar.Message = state.Error ?? "";
        GlobalErrorBar.IsOpen = !string.IsNullOrEmpty(state.Error);

        UpdateActivePage(state);
    }

    internal void CloseForExit()
    {
        exiting = true;
        AppWindow.Closing -= OnClosing;
        AppWindow.Changed -= OnWindowChanged;
        Close();
    }

    private void SelectNavItem(string tag)
    {
        foreach (var item in NavView.MenuItems.OfType<NavigationViewItem>()
                     .Concat(NavView.FooterMenuItems.OfType<NavigationViewItem>()))
        {
            if (Equals(item.Tag, tag))
            {
                NavView.SelectedItem = item;
                return;
            }
        }
    }

    private void OnNavSelectionChanged(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        string target = (args.SelectedItem as NavigationViewItem)?.Tag as string ?? "overview";
        ShowPage(target);
    }

    private void ShowPage(string tag)
    {
        currentPage = tag;
        FrameworkElement page = tag switch
        {
            "sound" => soundPage ??= new SoundPage(onCommandInvoked),
            "devices" => devicesPage ??= new DevicesPage(onCommandInvoked),
            "settings" => settingsPage ??= new SettingsPage(onCommandInvoked, onPreviewFlyout, onQuitRequested),
            _ => overviewPage ??= new OverviewPage(onCommandInvoked)
        };

        PageHost.Children.Clear();
        PageHost.Children.Add(page);
        UpdateActivePage(snapshot ?? getSnapshot());
    }

    private void UpdateActivePage(Snapshot state)
    {
        switch (currentPage)
        {
            case "overview":
                overviewPage?.ApplySnapshot(state);
                break;
            case "sound":
                soundPage?.ApplySnapshot(state);
                break;
            case "devices":
                devicesPage?.ApplySnapshot(state);
                break;
            case "settings":
                settingsPage?.ApplySnapshot(state);
                break;
        }
    }

    private void OnHeaderDisconnectClicked(object sender, RoutedEventArgs args)
    {
        Native.Run(new { action = "disconnect" });
        onCommandInvoked();
    }

    private void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (exiting)
            return;

        var prefs = (snapshot ?? getSnapshot()).Preferences;
        if (prefs.CloseToTray)
        {
            args.Cancel = true;
            AppWindow.Hide();
        }
        else
        {
            args.Cancel = true;
            DispatcherQueue.TryEnqueue(() => onQuitRequested());
        }
    }

    private void OnWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (exiting || !args.DidPresenterChange)
            return;

        if (sender.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter &&
            (snapshot ?? getSnapshot()).Preferences.MinimizeToTray)
        {
            presenter.Restore();
            sender.Hide();
        }
    }
}
