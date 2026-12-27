using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HeadphoneControl.Pages;

public sealed partial class SettingsPage : UserControl
{
    private static readonly int[] DefaultLowBattery = [20, 10, 5];

    private readonly HeadphoneState state;
    private readonly Action onPreviewFlyout;
    private readonly Action onQuitRequested;
    private readonly TextBox[] shortcutBoxes;
    private readonly ComboBox[] alertCombos;
    private bool syncing;

    internal SettingsPage(HeadphoneState state, Action onPreviewFlyout, Action onQuitRequested)
    {
        this.state = state;
        this.onPreviewFlyout = onPreviewFlyout;
        this.onQuitRequested = onQuitRequested;
        syncing = true;
        InitializeComponent();

        shortcutBoxes = [ShortcutAncBox, ShortcutAmbientBox, ShortcutOffBox];
        alertCombos = [AlertFirstCombo, AlertSecondCombo, AlertThirdCombo];
        foreach (var combo in alertCombos)
            PopulateAlertCombo(combo);
        syncing = false;

        SyncPreferences(state.Preferences);
        state.SnapshotApplied += OnSnapshotApplied;
        Unloaded += OnUnloaded;
    }

    private void OnUnloaded(object sender, RoutedEventArgs args)
    {
        state.SnapshotApplied -= OnSnapshotApplied;
        Unloaded -= OnUnloaded;
    }

    private static void PopulateAlertCombo(ComboBox combo)
    {
        combo.Items.Add(new ComboBoxItem { Content = "Disabled", Tag = "0" });
        for (int level = 5; level <= 50; level += 5)
            combo.Items.Add(new ComboBoxItem { Content = $"{level}%", Tag = level.ToString(CultureInfo.InvariantCulture) });
    }

    private void OnSnapshotApplied(Snapshot snapshot) => SyncPreferences(snapshot.Preferences);

    private void SyncPreferences(PreferencesDto prefs)
    {
        syncing = true;
        try
        {
            CloseToTraySwitch.IsOn = prefs.CloseToTray;
            MinimizeToTraySwitch.IsOn = prefs.MinimizeToTray;
            StartupSwitch.IsOn = prefs.Startup;
            SoundSwitch.IsOn = prefs.NotificationSound;
            FullChargeSwitch.IsOn = prefs.FullCharge;

            string theme = string.IsNullOrEmpty(prefs.Theme) ? "system" : prefs.Theme;
            ThemeHelper.SelectComboByTag(ThemeCombo, theme, fallbackIndex: 0);

            for (int i = 0; i < shortcutBoxes.Length; i++)
            {
                if (!shortcutBoxes[i].FocusState.HasFlag(FocusState.Keyboard))
                    shortcutBoxes[i].Text = i < prefs.Shortcuts.Length ? prefs.Shortcuts[i] : "";
            }

            for (int i = 0; i < alertCombos.Length; i++)
            {
                int level = i < prefs.LowBattery.Length ? prefs.LowBattery[i] : DefaultLowBattery[i];
                ThemeHelper.SelectComboByTag(alertCombos[i], level, fallbackIndex: 0);
            }
        }
        finally
        {
            syncing = false;
        }
    }

    private static int ReadAlertLevel(ComboBox combo, int fallback) =>
        ThemeHelper.TryGetSelectedIntTag(combo, out int val) ? val : fallback;

    private async void CommitPreferences(Func<PreferencesDto, PreferencesDto> update)
    {
        SaveErrorBar.IsOpen = false;
        if (await state.UpdatePreferencesAsync(update) is { } error)
        {
            SaveErrorBar.Message = error;
            SaveErrorBar.IsOpen = true;
        }
    }

    private void OnPreferenceToggled(object sender, RoutedEventArgs args)
    {
        if (syncing || sender is not ToggleSwitch toggle)
            return;

        bool enabled = toggle.IsOn;
        CommitPreferences(prefs => toggle.Name switch
        {
            nameof(CloseToTraySwitch) => prefs with { CloseToTray = enabled },
            nameof(MinimizeToTraySwitch) => prefs with { MinimizeToTray = enabled },
            nameof(StartupSwitch) => prefs with { Startup = enabled },
            nameof(SoundSwitch) => prefs with { NotificationSound = enabled },
            nameof(FullChargeSwitch) => prefs with { FullCharge = enabled },
            _ => prefs
        });
    }

    private void OnThemeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (syncing || ThemeCombo.SelectedItem is not ComboBoxItem { Tag: string theme })
            return;

        CommitPreferences(prefs => prefs with { Theme = theme });
    }

    private void OnApplyShortcutsClicked(object sender, RoutedEventArgs args)
    {
        string[] shortcuts = [.. shortcutBoxes.Select(box => box.Text.Trim())];
        CommitPreferences(prefs => prefs with { Shortcuts = shortcuts });
    }

    private void OnAlertThresholdChanged(object sender, SelectionChangedEventArgs args)
    {
        if (syncing)
            return;

        int[] levels = [.. alertCombos.Select((combo, i) => ReadAlertLevel(combo, DefaultLowBattery[i]))];
        CommitPreferences(prefs => prefs with { LowBattery = levels });
    }

    private void OnPreviewFlyoutClicked(object sender, RoutedEventArgs args) => onPreviewFlyout();
    private void OnQuitClicked(object sender, RoutedEventArgs args) => onQuitRequested();
}
