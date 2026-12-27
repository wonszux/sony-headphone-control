// Taskbar-edge docking, clipping, and smooth entrance/exit slide animations.
// Adapted from Sonago (MIT License). See NOTICE.

using Microsoft.UI.Xaml;
using Windows.Foundation;
using Windows.Graphics;
using Windows.UI.ViewManagement;

namespace HeadphoneControl;

public sealed partial class FlyoutWindow
{
    private readonly UISettings uiSettings = new();
    private readonly SlideAnimator animator = new();
    private Placement? placement;
    private RectInt32 viewport;
    private (int X, int Y) outward;
    private int travel;
    private double panelScale;
    private int offset;
    private int resizeVersion;

    private async Task ResizeAsync(bool newAnchor = false, bool slideIn = false)
    {
        int version = ++resizeVersion;
        int presentation = showVersion;
        var outer = AppWindow.Size;
        var clientSize = AppWindow.ClientSize;
        double currentScale = WindowDpi() / 96d;
        double frameWidth = Math.Max(0, outer.Width - clientSize.Width) / currentScale;
        double frameHeight = Math.Max(0, outer.Height - clientSize.Height) / currentScale;

        QuickPanel.Measure(new Size(Math.Max(1, PanelWidth - frameWidth), double.PositiveInfinity));
        double contentHeight = QuickPanel.DesiredSize.Height;
        var place = await client.CallAsync<Placement>(new
        {
            action = "place_flyout",
            width = PanelWidth,
            height = (int)Math.Ceiling(contentHeight + frameHeight)
        });
        if (exiting || !shown || version != resizeVersion || presentation != showVersion)
            return;

        var bounds = new RectInt32(place.X, place.Y, place.Width, place.Height);
        bool samePlacement = placement == place;
        if (!newAnchor && samePlacement)
            return;

        bool reversing = animator.IsRunning && samePlacement;
        animator.Stop();
        placement = place;
        panelScale = place.Dpi / 96d;

        var work = place.WorkArea;
        outward = place.Outward;
        int gap = place.Edge switch
        {
            TaskbarEdge.Left => bounds.X - work.Left,
            TaskbarEdge.Top => bounds.Y - work.Top,
            TaskbarEdge.Right => work.Right - bounds.X - bounds.Width,
            _ => work.Bottom - bounds.Y - bounds.Height
        };
        travel = gap + (outward.X == 0 ? bounds.Height : bounds.Width);
        viewport = new RectInt32(
            bounds.X - (outward.X < 0 ? gap : 0),
            bounds.Y - (outward.Y < 0 ? gap : 0),
            bounds.Width + Math.Abs(outward.X) * gap,
            bounds.Height + Math.Abs(outward.Y) * gap);
        Root.Padding = new Thickness(
            (bounds.X - viewport.X) / panelScale,
            (bounds.Y - viewport.Y) / panelScale,
            (viewport.X + viewport.Width - bounds.X - bounds.Width) / panelScale,
            (viewport.Y + viewport.Height - bounds.Y - bounds.Height) / panelScale);
        AppWindow.MoveAndResize(viewport);

        bool animate = slideIn && uiSettings.AnimationsEnabled;
        SetOffset(animate ? (reversing ? offset : travel - 1) : 0);
        if (animate)
            StartSlide(offset);
    }

    private void SlideOut()
    {
        if (!uiSettings.AnimationsEnabled || placement is null)
        {
            FinishSlide();
            return;
        }
        StartSlide(offset);
    }

    private void StartSlide(int from)
    {
        int to = shown ? 0 : travel - 1;
        animator.Start(
            shown ? 200 : 150,
            easeOut: shown,
            eased =>
            {
                int next = from + (int)Math.Round((to - from) * eased);
                if (next != offset)
                    SetOffset(next);
            },
            FinishSlide);
    }

    private void SetOffset(int pixels)
    {
        var place = placement!;
        offset = pixels;
        int dx = outward.X * pixels;
        int dy = outward.Y * pixels;
        PanelOffset.X = dx / panelScale;
        PanelOffset.Y = dy / panelScale;
        int x = place.X - viewport.X + dx;
        int y = place.Y - viewport.Y + dy;
        if (SystemBackdrop is CompactBackdrop backdrop)
            backdrop.MoveTo(x, y);
        WindowInterop.ClipPanel(
            hwnd,
            Math.Max(0, x),
            Math.Max(0, y),
            Math.Min(viewport.Width, x + place.Width),
            Math.Min(viewport.Height, y + place.Height));
    }

    private void FinishSlide()
    {
        animator.Stop();
        if (!shown)
        {
            AppWindow.Hide();
            OnHiddenComplete();
        }
        else
        {
            SetOffset(0);
        }
    }

    private uint WindowDpi()
    {
        uint dpi = WindowInterop.GetDpiForWindow(hwnd);
        return dpi == 0 ? 96 : dpi;
    }
}
