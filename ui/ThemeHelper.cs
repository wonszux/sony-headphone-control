using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.UI;

namespace HeadphoneControl;

internal static class ThemeHelper
{
    internal static ElementTheme Parse(string? theme) => theme switch
    {
        "light" => ElementTheme.Light,
        "dark" => ElementTheme.Dark,
        _ => ElementTheme.Default
    };

    internal static void Apply(FrameworkElement root, string? theme, AppWindowTitleBar? titleBar = null)
    {
        var requested = Parse(theme);
        if (root.RequestedTheme != requested)
            root.RequestedTheme = requested;

        if (titleBar is not null)
            SyncTitleBar(titleBar, root.ActualTheme);
    }

    internal static void SyncTitleBar(AppWindowTitleBar titleBar, ElementTheme actualTheme)
    {
        bool dark = actualTheme == ElementTheme.Dark;
        titleBar.ButtonBackgroundColor = Colors.Transparent;
        titleBar.ButtonInactiveBackgroundColor = Colors.Transparent;
        titleBar.ButtonForegroundColor = dark ? Colors.White : Color.FromArgb(255, 26, 26, 26);
        titleBar.ButtonInactiveForegroundColor = dark
            ? Color.FromArgb(255, 160, 160, 160)
            : Color.FromArgb(255, 110, 110, 110);
        titleBar.ButtonHoverBackgroundColor = dark
            ? Color.FromArgb(24, 255, 255, 255)
            : Color.FromArgb(16, 0, 0, 0);
        titleBar.ButtonPressedBackgroundColor = dark
            ? Color.FromArgb(36, 255, 255, 255)
            : Color.FromArgb(26, 0, 0, 0);
    }

    internal static string BatteryGlyph(BatteryDto battery)
    {
        if (battery.Charging == 1)
        {
            return battery.Level switch
            {
                >= 95 => "\uEBAB",
                >= 85 => "\uEBAA",
                >= 75 => "\uEBA9",
                >= 65 => "\uEBA8",
                >= 55 => "\uEBA7",
                >= 45 => "\uEBA6",
                >= 35 => "\uEBA5",
                >= 25 => "\uEBA4",
                >= 15 => "\uEBA3",
                >= 5 => "\uEBA2",
                _ => "\uEBA1"
            };
        }

        return battery.Level switch
        {
            >= 95 => "\uE83F",
            >= 85 => "\uE859",
            >= 75 => "\uE858",
            >= 65 => "\uE857",
            >= 55 => "\uE856",
            >= 45 => "\uE855",
            >= 35 => "\uE854",
            >= 25 => "\uE853",
            >= 15 => "\uE852",
            >= 5 => "\uE851",
            _ => "\uE850"
        };
    }

    internal static string CodecLabel(int codec) => codec switch
    {
        0 => "Negotiating",
        1 => "SBC",
        2 => "AAC",
        0x10 => "LDAC",
        0x20 => "aptX",
        0x21 => "aptX HD",
        0x30 => "LC3",
        _ => "Unknown"
    };
}
