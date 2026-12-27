using System.ComponentModel;
using HeadphoneControl.Pages;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics;

namespace HeadphoneControl;

public sealed partial class MainWindow : Window
{
    public HeadphoneState State { get; }

    private readonly Action onPreviewFlyout;
    private readonly Action onQuitRequested;
    private readonly Action onHiddenToTray;
    private readonly nint hwnd;
    private readonly MainWindowPlacement? placement;

    private string currentPage = "overview";
    private RectInt32 restoredBounds;
    private bool visible;
    private bool exiting;
    private bool sizedOnce;

    internal bool IsVisible => visible;

    internal MainWindow(
        HeadphoneState state,
        Action onPreviewFlyout,
        Action onQuitRequested,
        Action onHiddenToTray,
        MainWindowPlacement? placement)
    {
        State = state;
        this.onPreviewFlyout = onPreviewFlyout;
        this.onQuitRequested = onQuitRequested;
        this.onHiddenToTray = onHiddenToTray;
        this.placement = placement;

        InitializeComponent();

        hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "app.ico"));

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        EnsureBackdrop();

        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.PreferredMinimumWidth = 640;
            presenter.PreferredMinimumHeight = 480;
        }

        State.PropertyChanged += OnStatePropertyChanged;
        AppWindow.Closing += OnClosing;
        AppWindow.Changed += OnWindowChanged;

        SelectNavItem(placement?.Page ?? "overview");
    }

    internal void Present(string? page = null)
    {
        bool restoreMaximized = false;
        if (!sizedOnce)
        {
            sizedOnce = true;
            restoredBounds = InitialBounds();
            AppWindow.MoveAndResize(restoredBounds);
            restoreMaximized = placement is { Maximized: true };
        }

        ApplyTheme();

        string target = string.IsNullOrEmpty(page) ? currentPage : page;
        if (target != currentPage)
            SelectNavItem(target);
        else if (PageHost.Children.Count == 0)
            ShowPage(target);

        visible = true;
        AppWindow.Show();
        if (restoreMaximized && AppWindow.Presenter is OverlappedPresenter presenter)
            presenter.Maximize();
        Activate();
        WindowInterop.BringToFront(hwnd);
    }

    private RectInt32 InitialBounds()
    {
        if (placement is { } saved)
        {
            var bounds = new RectInt32(saved.X, saved.Y, saved.Width, saved.Height);
            if (DisplayArea.GetFromRect(bounds, DisplayAreaFallback.None) is not null)
                return bounds;
        }

        double scale = Math.Max(96u, WindowInterop.GetDpiForWindow(hwnd)) / 96d;
        int width = (int)Math.Round(860 * scale);
        int height = (int)Math.Round(660 * scale);
        var work = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        return new RectInt32(
            work.X + Math.Max(0, (work.Width - width) / 2),
            work.Y + Math.Max(0, (work.Height - height) / 2),
            width, height);
    }

    internal MainWindowPlacement CapturePlacement() => new(currentPage,
        restoredBounds.X, restoredBounds.Y, restoredBounds.Width, restoredBounds.Height,
        AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Maximized });

    private void HideToTray()
    {
        if (!visible)
            return;

        visible = false;
        AppWindow.Hide();
        PageHost.Children.Clear();
        onHiddenToTray();
    }

    private void EnsureBackdrop()
    {
        if (SystemBackdrop is not null)
            return;

        if (MicaController.IsSupported())
            SystemBackdrop = new MicaBackdrop { Kind = MicaKind.Base };
        else if (DesktopAcrylicController.IsSupported())
            SystemBackdrop = new DesktopAcrylicBackdrop();
    }

    internal void CloseForExit()
    {
        exiting = true;
        visible = false;
        State.PropertyChanged -= OnStatePropertyChanged;
        AppWindow.Closing -= OnClosing;
        AppWindow.Changed -= OnWindowChanged;
        PageHost.Children.Clear();
        SystemBackdrop = null;
        Close();
    }

    private void OnStatePropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (visible && e.PropertyName == nameof(HeadphoneState.Theme))
            ApplyTheme();
    }

    private void ApplyTheme() => ThemeHelper.Apply(Root, State.Theme, AppWindow.TitleBar);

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
            "sound" => new SoundPage(State),
            "devices" => new DevicesPage(State),
            "settings" => new SettingsPage(State, onPreviewFlyout, onQuitRequested),
            _ => new OverviewPage(State)
        };

        PageHost.Children.Clear();
        PageHost.Children.Add(page);
    }

    private void OnHeaderDisconnectClicked(object sender, RoutedEventArgs args) => State.Disconnect();

    private void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (exiting)
            return;

        args.Cancel = true;
        if (State.Preferences.CloseToTray)
            HideToTray();
        else
            DispatcherQueue.TryEnqueue(() => onQuitRequested());
    }

    private void OnWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (exiting || !visible || sender.Presenter is not OverlappedPresenter presenter)
            return;

        if (presenter.State == OverlappedPresenterState.Restored && (args.DidPositionChange || args.DidSizeChange))
        {
            var position = sender.Position;
            var size = sender.Size;
            restoredBounds = new RectInt32(position.X, position.Y, size.Width, size.Height);
        }

        if (args.DidPresenterChange && presenter.State == OverlappedPresenterState.Minimized &&
            State.Preferences.MinimizeToTray)
        {
            presenter.Restore();
            HideToTray();
        }
    }
}
