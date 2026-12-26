using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HeadphoneControl.Pages;

public sealed partial class SettingsPage : UserControl
{
    private readonly Action onCommandInvoked;
    private readonly Action onPreviewFlyout;
    private readonly Action onQuitRequested;
    private PreferencesDto? currentPrefs;
    private bool updatingUi;

    internal SettingsPage(Action onCommandInvoked, Action onPreviewFlyout, Action onQuitRequested)
    {
        this.onCommandInvoked = onCommandInvoked;
        this.onPreviewFlyout = onPreviewFlyout;
        this.onQuitRequested = onQuitRequested;
        updatingUi = true;
        InitializeComponent();

        PopulateAlertCombo(AlertFirstCombo);
        PopulateAlertCombo(AlertSecondCombo);
        PopulateAlertCombo(AlertThirdCombo);
        updatingUi = false;
    }

    private static void PopulateAlertCombo(ComboBox combo)
    {
        combo.Items.Add(new ComboBoxItem { Content = "Disabled", Tag = 0 });
        for (int level = 5; level <= 50; level += 5)
        {
            combo.Items.Add(new ComboBoxItem { Content = $"{level}%", Tag = level });
        }
    }

    internal void ApplySnapshot(Snapshot state)
    {
        var prefs = state.Preferences;
        currentPrefs = prefs;
        updatingUi = true;
        try
        {
            CloseToTraySwitch.IsOn = prefs.CloseToTray;
            MinimizeToTraySwitch.IsOn = prefs.MinimizeToTray;
            StartupSwitch.IsOn = prefs.Startup;
            SoundSwitch.IsOn = prefs.NotificationSound;
            FullChargeSwitch.IsOn = prefs.FullCharge;

            SelectTheme(prefs.Theme);

            if (!ShortcutAncBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutAncBox.Text = prefs.Shortcuts.Length > 0 ? prefs.Shortcuts[0] : "";
            if (!ShortcutAmbientBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutAmbientBox.Text = prefs.Shortcuts.Length > 1 ? prefs.Shortcuts[1] : "";
            if (!ShortcutOffBox.FocusState.HasFlag(FocusState.Keyboard))
                ShortcutOffBox.Text = prefs.Shortcuts.Length > 2 ? prefs.Shortcuts[2] : "";

            SelectAlertLevel(AlertFirstCombo, prefs.LowBattery.Length > 0 ? prefs.LowBattery[0] : 20);
            SelectAlertLevel(AlertSecondCombo, prefs.LowBattery.Length > 1 ? prefs.LowBattery[1] : 10);
            SelectAlertLevel(AlertThirdCombo, prefs.LowBattery.Length > 2 ? prefs.LowBattery[2] : 5);
        }
        finally
        {
            updatingUi = false;
        }
    }

    private void SelectTheme(string? theme)
    {
        string target = string.IsNullOrEmpty(theme) ? "system" : theme;
        for (int i = 0; i < ThemeCombo.Items.Count; i++)
        {
            if (ThemeCombo.Items[i] is ComboBoxItem item && Equals(item.Tag?.ToString(), target))
            {
                if (ThemeCombo.SelectedIndex != i)
                    ThemeCombo.SelectedIndex = i;
                return;
            }
        }
        ThemeCombo.SelectedIndex = 0;
    }

    private static void SelectAlertLevel(ComboBox combo, int level)
    {
        for (int i = 0; i < combo.Items.Count; i++)
        {
            if (combo.Items[i] is ComboBoxItem item && item.Tag is int val && val == level)
            {
                if (combo.SelectedIndex != i)
                    combo.SelectedIndex = i;
                return;
            }
        }
        combo.SelectedIndex = 0;
    }

    private static int ReadAlertLevel(ComboBox combo, int fallback) =>
        combo.SelectedItem is ComboBoxItem { Tag: int val } ? val : fallback;

    private void CommitPreferences(PreferencesDto next)
    {
        SaveErrorBar.IsOpen = false;
        try
        {
            Native.Run(new { action = "update_preferences", preferences = next });
            onCommandInvoked();
        }
        catch (InvalidOperationException error)
        {
            SaveErrorBar.Message = error.Message;
            SaveErrorBar.IsOpen = true;
            if (currentPrefs is not null)
                onCommandInvoked();
        }
    }

    private void OnPreferenceToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi || currentPrefs is null)
            return;

        var next = currentPrefs with
        {
            CloseToTray = CloseToTraySwitch.IsOn,
            MinimizeToTray = MinimizeToTraySwitch.IsOn,
            Startup = StartupSwitch.IsOn,
            NotificationSound = SoundSwitch.IsOn,
            FullCharge = FullChargeSwitch.IsOn
        };
        CommitPreferences(next);
    }

    private void OnThemeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || currentPrefs is null || ThemeCombo.SelectedItem is not ComboBoxItem { Tag: string theme })
            return;

        CommitPreferences(currentPrefs with { Theme = theme });
    }

    private void OnApplyShortcutsClicked(object sender, RoutedEventArgs args)
    {
        if (currentPrefs is null)
            return;

        var next = currentPrefs with
        {
            Shortcuts =
            [
                ShortcutAncBox.Text.Trim(),
                ShortcutAmbientBox.Text.Trim(),
                ShortcutOffBox.Text.Trim()
            ]
        };
        CommitPreferences(next);
    }

    private void OnAlertThresholdChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || currentPrefs is null)
            return;

        var next = currentPrefs with
        {
            LowBattery =
            [
                ReadAlertLevel(AlertFirstCombo, 20),
                ReadAlertLevel(AlertSecondCombo, 10),
                ReadAlertLevel(AlertThirdCombo, 5)
            ]
        };
        CommitPreferences(next);
    }

    private void OnPreviewFlyoutClicked(object sender, RoutedEventArgs args) => onPreviewFlyout();
    private void OnQuitClicked(object sender, RoutedEventArgs args) => onQuitRequested();
}
