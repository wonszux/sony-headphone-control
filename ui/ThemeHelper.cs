using System.Globalization;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.UI;

namespace HeadphoneControl;

public static class ThemeHelper
{
    private static readonly SolidColorBrush ConnectedBrush = new(Color.FromArgb(255, 16, 185, 129));
    private static readonly SolidColorBrush BusyBrush = new(Color.FromArgb(255, 245, 158, 11));
    private static readonly SolidColorBrush OfflineBrush = new(Color.FromArgb(255, 138, 144, 158));

    public static SolidColorBrush StatusBrush(ConnectionStatusKind kind) => kind switch
    {
        ConnectionStatusKind.Connected => ConnectedBrush,
        ConnectionStatusKind.Busy => BusyBrush,
        _ => OfflineBrush
    };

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
            SyncTitleBar(titleBar, requested);
    }

    internal static void SyncTitleBar(AppWindowTitleBar titleBar, ElementTheme requestedTheme)
    {
        titleBar.PreferredTheme = requestedTheme switch
        {
            ElementTheme.Light => TitleBarTheme.Light,
            ElementTheme.Dark => TitleBarTheme.Dark,
            _ => TitleBarTheme.UseDefaultAppMode
        };
    }

    internal static void SelectComboByTag(ComboBox combo, int target, int fallbackIndex = -1) =>
        SelectComboByTag(combo, target.ToString(CultureInfo.InvariantCulture), fallbackIndex);

    internal static void SelectComboByTag(ComboBox combo, string target, int fallbackIndex = -1)
    {
        for (int i = 0; i < combo.Items.Count; i++)
        {
            if (combo.Items[i] is ComboBoxItem item && Equals(item.Tag?.ToString(), target))
            {
                if (combo.SelectedIndex != i)
                    combo.SelectedIndex = i;
                return;
            }
        }
        if (combo.SelectedIndex != fallbackIndex)
            combo.SelectedIndex = fallbackIndex;
    }

    internal static bool TryGetSelectedIntTag(ComboBox combo, out int value)
    {
        if (combo.SelectedItem is ComboBoxItem item && int.TryParse(item.Tag?.ToString(), out value))
            return true;
        value = 0;
        return false;
    }
}
