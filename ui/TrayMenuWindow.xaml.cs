// Acrylic animated tray context menu anchored to the notification icon.
// Adapted from Sonago (MIT License). See NOTICE.

using System.ComponentModel;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.Graphics;
using Windows.UI.ViewManagement;

namespace HeadphoneControl;

public sealed partial class TrayMenuWindow : Window
{
    private const int SlideDistanceDip = 12;
    private const double EntranceMilliseconds = 160;
    private const double ExitMilliseconds = 110;

    public HeadphoneState State { get; }

    private readonly Action<string?> openMain;
    private readonly Action requestExit;
    private readonly Action onHidden;
    private readonly UiClient client;
    private readonly UISettings uiSettings = new();
    private readonly SlideAnimator animator = new();
    private RectInt32 restingBounds;
    private PointInt32 slideOffset;
    private Action? afterDismiss;
    private bool shown;
    private bool exiting;
    private int showVersion;

    internal bool IsShown => shown;

    internal TrayMenuWindow(
        HeadphoneState state,
        UiClient client,
        Action<string?> openMain,
        Action requestExit,
        Action onHidden)
    {
        State = state;
        this.client = client;
        this.openMain = openMain;
        this.requestExit = requestExit;
        this.onHidden = onHidden;
        InitializeComponent();

        var presenter = OverlappedPresenter.Create();
        presenter.SetBorderAndTitleBar(true, false);
        presenter.IsResizable = false;
        presenter.IsMaximizable = false;
        presenter.IsMinimizable = false;
        presenter.IsAlwaysOnTop = true;
        AppWindow.SetPresenter(presenter);
        AppWindow.IsShownInSwitchers = false;
        WindowInterop.DisableWindowTransitions(WinRT.Interop.WindowNative.GetWindowHandle(this));

        ThemeHelper.Apply(Root, State.Theme);
        State.PropertyChanged += OnStatePropertyChanged;

        Activated += (_, args) =>
        {
            if (args.WindowActivationState == WindowActivationState.Deactivated)
                Dismiss();
        };
        AppWindow.Closing += OnClosing;
        Root.Loaded += (_, _) =>
        {
            if (shown)
                OpenButton.Focus(FocusState.Programmatic);
        };
    }

    private void OnStatePropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (shown && e.PropertyName == nameof(HeadphoneState.Theme))
            ThemeHelper.Apply(Root, State.Theme);
    }

    internal async Task ShowAtTrayAsync()
    {
        if (exiting || afterDismiss is not null)
            return;

        int version = ++showVersion;
        ThemeHelper.Apply(Root, State.Theme);
        Bindings.Update();
        Root.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        var content = Root.DesiredSize;
        var frame = AppWindow.Size;
        var clientSize = AppWindow.ClientSize;
        double scale = Math.Max(96u, WindowInterop.GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(this))) / 96d;
        var place = await client.CallAsync<Placement>(new
        {
            action = "place_tray_menu",
            width = (int)Math.Ceiling(content.Width + Math.Max(0, frame.Width - clientSize.Width) / scale),
            height = (int)Math.Ceiling(content.Height + Math.Max(0, frame.Height - clientSize.Height) / scale)
        });
        if (exiting || version != showVersion)
            return;

        var bounds = new RectInt32(place.X, place.Y, place.Width, place.Height);
        var outward = place.Outward;
        int distance = (int)Math.Round(SlideDistanceDip * place.Dpi / 96d);
        var nextOffset = new PointInt32(outward.X * distance, outward.Y * distance);
        bool samePlacement = restingBounds.Equals(bounds) && slideOffset.Equals(nextOffset);
        if (shown && samePlacement)
            return;

        slideOffset = nextOffset;
        var rest = new PointInt32(bounds.X, bounds.Y);
        var initial = rest;
        if (uiSettings.AnimationsEnabled)
        {
            if (animator.IsRunning && samePlacement)
                initial = AppWindow.Position;
            else if (!shown)
                initial = new PointInt32(rest.X + slideOffset.X, rest.Y + slideOffset.Y);
        }

        animator.Stop();
        restingBounds = bounds;
        bounds.X = initial.X;
        bounds.Y = initial.Y;
        AppWindow.MoveAndResize(bounds);
        shown = true;
        Root.IsHitTestVisible = true;
        Activate();
        if (shown && !initial.Equals(rest))
            AnimatePosition(initial, rest, EntranceMilliseconds, easeOut: true, () => AppWindow.Move(rest));
        if (shown && Root.IsLoaded)
            OpenButton.Focus(FocusState.Programmatic);
    }

    internal void Dismiss() => Dismiss(null);

    private void Dismiss(Action? completion)
    {
        ++showVersion;
        if (!shown || exiting)
            return;

        shown = false;
        Root.IsHitTestVisible = false;
        afterDismiss = completion;
        animator.Stop();
        var from = AppWindow.Position;
        var to = new PointInt32(restingBounds.X + slideOffset.X, restingBounds.Y + slideOffset.Y);
        if (uiSettings.AnimationsEnabled && !from.Equals(to))
            AnimatePosition(from, to, ExitMilliseconds, easeOut: false, FinishDismiss);
        else
            FinishDismiss();
    }

    private void AnimatePosition(PointInt32 from, PointInt32 to, double durationMs, bool easeOut, Action onComplete)
    {
        animator.Start(
            durationMs,
            easeOut,
            eased =>
            {
                var next = new PointInt32(
                    from.X + (int)Math.Round((to.X - from.X) * eased),
                    from.Y + (int)Math.Round((to.Y - from.Y) * eased));
                if (!AppWindow.Position.Equals(next))
                    AppWindow.Move(next);
            },
            onComplete);
    }

    private void FinishDismiss()
    {
        if (exiting)
            return;

        AppWindow.Hide();
        var completion = afterDismiss;
        afterDismiss = null;
        completion?.Invoke();
        onHidden();
    }

    internal void CloseForExit()
    {
        if (exiting)
            return;

        exiting = true;
        shown = false;
        afterDismiss = null;
        animator.Stop();
        State.PropertyChanged -= OnStatePropertyChanged;
        AppWindow.Closing -= OnClosing;
        SystemBackdrop = null;
        Close();
    }

    private void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (exiting)
            return;

        args.Cancel = true;
        DispatcherQueue.TryEnqueue(() => Dismiss());
    }

    private void DismissWithKeyboard(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        Dismiss();
        client.Post(new { action = "focus_tray" });
    }

    private void Open(object sender, RoutedEventArgs args) => Dismiss(() => openMain("overview"));
    private void OpenSettings(object sender, RoutedEventArgs args) => Dismiss(() => openMain("settings"));
    private void SelectAnc(object sender, RoutedEventArgs args) => Dismiss(() => State.SetNoiseMode(NoiseMode.Cancel));
    private void SelectAmbient(object sender, RoutedEventArgs args) => Dismiss(() => State.SetNoiseMode(NoiseMode.Ambient));
    private void SelectOff(object sender, RoutedEventArgs args) => Dismiss(() => State.SetNoiseMode(NoiseMode.Off));
    private void ToggleConnection(object sender, RoutedEventArgs args) => Dismiss(() => State.ToggleConnection());
    private void Exit(object sender, RoutedEventArgs args) => Dismiss(requestExit);
}
