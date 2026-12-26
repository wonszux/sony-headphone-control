using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;

namespace HeadphoneControl.Pages;

public sealed partial class SoundPage : UserControl
{
    private const int CustomEqPreset = 0xa0;

    private static readonly (string Short, string Accessible)[] Frequencies =
    [
        ("31", "31 Hz"),
        ("63", "63 Hz"),
        ("125", "125 Hz"),
        ("250", "250 Hz"),
        ("500", "500 Hz"),
        ("1k", "1 kHz"),
        ("2k", "2 kHz"),
        ("4k", "4 kHz"),
        ("8k", "8 kHz"),
        ("16k", "16 kHz"),
    ];

    private readonly Action onCommandInvoked;
    private readonly Slider[] sliders = new Slider[10];
    private readonly TextBlock[] gainLabels = new TextBlock[10];

    private Snapshot? snapshot;
    private PresetChoiceDto[] currentPresets = [];
    private int[]? draftBands;
    private int currentSpeakSensitivity;
    private int currentSpeakDelay;
    private int currentBackgroundRoom;
    private bool updatingUi;

    internal SoundPage(Action onCommandInvoked)
    {
        this.onCommandInvoked = onCommandInvoked;
        updatingUi = true;
        InitializeComponent();
        BuildBandSliders();
        updatingUi = false;
    }

    private void BuildBandSliders()
    {
        BandsGrid.ColumnDefinitions.Clear();
        BandsGrid.Children.Clear();

        for (int i = 0; i < 10; i++)
        {
            BandsGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            var stack = new StackPanel
            {
                HorizontalAlignment = HorizontalAlignment.Center,
                Spacing = 8
            };

            var gainText = new TextBlock
            {
                Text = "0",
                HorizontalAlignment = HorizontalAlignment.Center,
                Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"]
            };

            var slider = new Slider
            {
                Orientation = Orientation.Vertical,
                Height = 148,
                Minimum = -6,
                Maximum = 6,
                StepFrequency = 1,
                SnapsTo = SliderSnapsTo.StepValues,
                TickPlacement = TickPlacement.None,
                HorizontalAlignment = HorizontalAlignment.Center
            };
            AutomationProperties.SetName(slider, Frequencies[i].Accessible);
            int bandIndex = i;
            slider.ValueChanged += (_, args) => OnBandChanged(bandIndex, (int)Math.Round(args.NewValue));

            var freqText = new TextBlock
            {
                Text = Frequencies[i].Short,
                HorizontalAlignment = HorizontalAlignment.Center,
                Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
                Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"]
            };

            stack.Children.Add(gainText);
            stack.Children.Add(slider);
            stack.Children.Add(freqText);
            Grid.SetColumn(stack, i);
            BandsGrid.Children.Add(stack);

            sliders[i] = slider;
            gainLabels[i] = gainText;
        }
    }

    internal void ApplySnapshot(Snapshot state)
    {
        snapshot = state;
        updatingUi = true;
        try
        {
            bool connected = state.IsConnected;
            OfflineNotice.Visibility = connected ? Visibility.Collapsed : Visibility.Visible;
            ConnectedPanel.Visibility = connected ? Visibility.Visible : Visibility.Collapsed;
            if (!connected)
            {
                draftBands = null;
                return;
            }

            RenderEqualizer(state);
            RenderEffects(state);
        }
        finally
        {
            updatingUi = false;
        }
    }

    private void RenderEqualizer(Snapshot state)
    {
        bool active = state.ActiveControls;
        if (state.Eq is not { } eq)
        {
            EqPanel.Visibility = Visibility.Collapsed;
            EqUnavailableText.Visibility = Visibility.Visible;
            EqUnavailableText.Text = state.Syncing
                ? "Reading from the headphones…"
                : "The headphones didn’t report equalizer controls.";
            return;
        }

        EqPanel.Visibility = Visibility.Visible;
        EqUnavailableText.Visibility = Visibility.Collapsed;

        // Refresh preset dropdown only when preset options changed.
        if (!currentPresets.SequenceEqual(eq.Presets))
        {
            currentPresets = eq.Presets;
            PresetCombo.Items.Clear();
            foreach (var choice in currentPresets)
            {
                PresetCombo.Items.Add(new ComboBoxItem { Content = choice.Label, Tag = choice.Id });
            }
        }
        PresetCombo.IsEnabled = active && currentPresets.Length >= 2;
        int selectedIndex = Array.FindIndex(currentPresets, p => p.Id == eq.Preset);
        if (PresetCombo.SelectedIndex != selectedIndex)
            PresetCombo.SelectedIndex = selectedIndex;

        if (eq.Preset == CustomEqPreset && draftBands is not null && eq.Bands is not null &&
            draftBands.SequenceEqual(eq.Bands))
        {
            draftBands = null;
        }

        int[]? bands = draftBands ?? eq.Bands;
        if (bands is { Length: 10 })
        {
            EqCurveCard.Visibility = Visibility.Visible;
            StartFromFlatCard.Visibility = Visibility.Collapsed;
            UpdateBandVisuals(bands, active);

            bool pending = draftBands is not null && (eq.Preset != CustomEqPreset || eq.Bands is null || !draftBands.SequenceEqual(eq.Bands));
            CurveStatusText.Text = pending ? "Unapplied custom curve" : "Gain in dB";
            FlattenButton.IsEnabled = active && bands.Any(b => b != 0);
            DiscardButton.Visibility = draftBands is not null ? Visibility.Visible : Visibility.Collapsed;
            DiscardButton.IsEnabled = active;
            ApplyCurveButton.IsEnabled = active && pending;
        }
        else
        {
            EqCurveCard.Visibility = Visibility.Collapsed;
            StartFromFlatCard.Visibility = Visibility.Visible;
            StartFromFlatButton.IsEnabled = active;
        }
    }

    private void UpdateBandVisuals(int[] bands, bool active)
    {
        var accentBrush = (Brush)Application.Current.Resources["AccentTextFillColorPrimaryBrush"];
        var mutedBrush = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];
        for (int i = 0; i < 10; i++)
        {
            int gain = Math.Clamp(bands[i], -6, 6);
            sliders[i].IsEnabled = active;
            if ((int)sliders[i].Value != gain)
                sliders[i].Value = gain;
            gainLabels[i].Text = gain == 0 ? "0" : $"{gain:+#;-#;0}";
            gainLabels[i].Foreground = gain == 0 ? mutedBrush : accentBrush;
        }
    }

    private void RenderEffects(Snapshot state)
    {
        bool active = state.ActiveControls;
        bool hasAny = false;

        bool speakEnabled = state.TryGetSetting("speak", out int speakVal, out _) && speakVal == 0;
        int sens = 0;
        int delay = 0;
        bool hasSpeakDetails = speakEnabled && state.TryGetSetting("speak_details", out sens, out delay);
        SpeakSensitivityCard.Visibility = hasSpeakDetails ? Visibility.Visible : Visibility.Collapsed;
        SpeakResumeCard.Visibility = hasSpeakDetails ? Visibility.Visible : Visibility.Collapsed;
        if (hasSpeakDetails)
        {
            hasAny = true;
            currentSpeakSensitivity = sens;
            currentSpeakDelay = delay;
            SpeakSensitivityCombo.IsEnabled = active;
            SpeakSensitivityCombo.SelectedIndex = Math.Clamp(sens, 0, 2);
            SpeakResumeCombo.IsEnabled = active;
            SpeakResumeCombo.SelectedIndex = Math.Clamp(delay, 0, 3);
        }

        if (state.TryGetSetting("upmix", out int upmix, out _))
        {
            hasAny = true;
            SpatialUpmixCard.Visibility = Visibility.Visible;
            CinemaCard.Visibility = Visibility.Collapsed;
            SpatialUpmixCombo.IsEnabled = active;
            SpatialUpmixCombo.SelectedIndex = Math.Clamp(upmix, 0, 3);
        }
        else if (state.TryGetSetting("cinema", out int cinemaVal, out _))
        {
            hasAny = true;
            SpatialUpmixCard.Visibility = Visibility.Collapsed;
            CinemaCard.Visibility = Visibility.Visible;
            bool on = cinemaVal == 0;
            bool avail = state.IsListeningAvailable(4);
            CinemaCard.Description = !on && !avail
                ? "Unavailable in the current listening mode"
                : "Spatial sound for movies";
            CinemaSwitch.IsOn = on;
            CinemaSwitch.IsEnabled = active && (on || avail);
        }
        else
        {
            SpatialUpmixCard.Visibility = Visibility.Collapsed;
            CinemaCard.Visibility = Visibility.Collapsed;
        }

        if (state.TryGetSetting("background_music", out int bgVal, out int bgRoom))
        {
            hasAny = true;
            currentBackgroundRoom = bgRoom;
            bool on = bgVal == 0;
            bool avail = state.IsListeningAvailable(9);
            BackgroundMusicCard.Visibility = Visibility.Visible;
            BackgroundMusicCard.Description = !on && !avail
                ? "Unavailable in the current listening mode"
                : "Make audio sound like it’s playing around you";
            BackgroundMusicSwitch.IsOn = on;
            BackgroundMusicSwitch.IsEnabled = active && (on || avail);

            BackgroundRoomCard.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
            if (on)
            {
                BackgroundRoomCombo.IsEnabled = active;
                BackgroundRoomCombo.SelectedIndex = Math.Clamp(bgRoom, 0, 2);
            }
        }
        else
        {
            BackgroundMusicCard.Visibility = Visibility.Collapsed;
            BackgroundRoomCard.Visibility = Visibility.Collapsed;
        }

        EffectsSection.Visibility = hasAny ? Visibility.Visible : Visibility.Collapsed;
    }

    private void OnPresetChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || PresetCombo.SelectedItem is not ComboBoxItem { Tag: int preset })
            return;

        draftBands = null;
        Native.Run(new { action = "set_equalizer", preset, bands = (int[]?)null });
        onCommandInvoked();
    }

    private void OnBandChanged(int index, int value)
    {
        if (updatingUi || snapshot is null)
            return;

        draftBands ??= snapshot.Eq?.Bands is { Length: 10 } b ? [.. b] : new int[10];
        draftBands[index] = Math.Clamp(value, -6, 6);
        ApplySnapshot(snapshot);
    }

    private void OnFlattenClicked(object sender, RoutedEventArgs args)
    {
        if (snapshot is null)
            return;
        draftBands = new int[10];
        ApplySnapshot(snapshot);
    }

    private void OnStartFromFlatClicked(object sender, RoutedEventArgs args)
    {
        if (snapshot is null)
            return;
        draftBands = new int[10];
        ApplySnapshot(snapshot);
    }

    private void OnDiscardClicked(object sender, RoutedEventArgs args)
    {
        if (snapshot is null)
            return;
        draftBands = null;
        ApplySnapshot(snapshot);
    }

    private void OnApplyCurveClicked(object sender, RoutedEventArgs args)
    {
        if (draftBands is not { Length: 10 })
            return;
        Native.Run(new { action = "set_equalizer", preset = CustomEqPreset, bands = draftBands });
        onCommandInvoked();
    }

    private void OnSpeakSensitivityChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || SpeakSensitivityCombo.SelectedIndex < 0)
            return;
        Native.Run(new { action = "set_setting", setting = "speak_details", value = SpeakSensitivityCombo.SelectedIndex, secondary = currentSpeakDelay });
        onCommandInvoked();
    }

    private void OnSpeakResumeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || SpeakResumeCombo.SelectedIndex < 0)
            return;
        Native.Run(new { action = "set_setting", setting = "speak_details", value = currentSpeakSensitivity, secondary = SpeakResumeCombo.SelectedIndex });
        onCommandInvoked();
    }

    private void OnSpatialUpmixChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || SpatialUpmixCombo.SelectedIndex < 0)
            return;
        Native.Run(new { action = "set_setting", setting = "upmix", value = SpatialUpmixCombo.SelectedIndex, secondary = 0 });
        onCommandInvoked();
    }

    private void OnCinemaToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_setting", setting = "cinema", value = CinemaSwitch.IsOn ? 0 : 1, secondary = 0 });
        onCommandInvoked();
    }

    private void OnBackgroundMusicToggled(object sender, RoutedEventArgs args)
    {
        if (updatingUi)
            return;
        Native.Run(new { action = "set_setting", setting = "background_music", value = BackgroundMusicSwitch.IsOn ? 0 : 1, secondary = currentBackgroundRoom });
        onCommandInvoked();
    }

    private void OnBackgroundRoomChanged(object sender, SelectionChangedEventArgs args)
    {
        if (updatingUi || BackgroundRoomCombo.SelectedIndex < 0)
            return;
        Native.Run(new { action = "set_setting", setting = "background_music", value = 0, secondary = BackgroundRoomCombo.SelectedIndex });
        onCommandInvoked();
    }
}
