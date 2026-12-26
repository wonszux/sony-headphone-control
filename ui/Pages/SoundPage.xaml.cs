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

    public HeadphoneState State { get; }

    private readonly Slider[] sliders = new Slider[10];
    private readonly TextBlock[] gainLabels = new TextBlock[10];
    private PresetChoiceDto[] currentPresets = [];
    private int[]? draftBands;
    private bool syncingEq;

    internal SoundPage(HeadphoneState state)
    {
        State = state;
        InitializeComponent();
        BuildBandSliders();
        SyncEqualizer(State.CurrentSnapshot);

        State.SnapshotApplied += OnSnapshotApplied;
        Unloaded += OnUnloaded;
    }

    private void OnUnloaded(object sender, RoutedEventArgs args)
    {
        State.SnapshotApplied -= OnSnapshotApplied;
        Unloaded -= OnUnloaded;
    }

    private void BuildBandSliders()
    {
        var captionStyle = (Style)Application.Current.Resources["CaptionTextBlockStyle"];
        var secondaryBrush = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];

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
                Style = captionStyle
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
                Style = captionStyle,
                Foreground = secondaryBrush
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

    private void OnSnapshotApplied(Snapshot snapshot)
    {
        if (!snapshot.IsConnected)
            draftBands = null;
        SyncEqualizer(snapshot);
    }

    private void SyncEqualizer(Snapshot snapshot)
    {
        if (!snapshot.IsConnected || snapshot.Eq is not { } eq)
            return;

        syncingEq = true;
        try
        {
            bool active = snapshot.ActiveControls;

            if (!currentPresets.SequenceEqual(eq.Presets))
            {
                currentPresets = eq.Presets;
                PresetCombo.Items.Clear();
                foreach (var choice in currentPresets)
                    PresetCombo.Items.Add(new ComboBoxItem { Content = choice.Label, Tag = choice.Id });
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
                UpdateAllBands(bands, active);
                UpdateCurveButtons(eq, bands, active);
            }
            else
            {
                EqCurveCard.Visibility = Visibility.Collapsed;
                StartFromFlatCard.Visibility = Visibility.Visible;
            }
        }
        finally
        {
            syncingEq = false;
        }
    }

    private void UpdateAllBands(int[] bands, bool active)
    {
        for (int i = 0; i < 10; i++)
        {
            int gain = Math.Clamp(bands[i], -6, 6);
            sliders[i].IsEnabled = active;
            if ((int)sliders[i].Value != gain)
                sliders[i].Value = gain;
            UpdateBandLabel(i, gain);
        }
    }

    private void UpdateBandLabel(int index, int gain)
    {
        gainLabels[index].Text = gain == 0 ? "0" : $"{gain:+#;-#;0}";
        gainLabels[index].Foreground = (Brush)Application.Current.Resources[
            gain == 0 ? "TextFillColorSecondaryBrush" : "AccentTextFillColorPrimaryBrush"];
    }

    private void UpdateCurveButtons(EqualizerDto eq, int[] bands, bool active)
    {
        bool pending = draftBands is not null &&
            (eq.Preset != CustomEqPreset || eq.Bands is null || !draftBands.SequenceEqual(eq.Bands));
        CurveStatusText.Text = pending ? "Unapplied custom curve" : "Gain in dB";
        FlattenButton.IsEnabled = active && bands.Any(b => b != 0);
        DiscardButton.Visibility = draftBands is not null ? Visibility.Visible : Visibility.Collapsed;
        DiscardButton.IsEnabled = active;
        ApplyCurveButton.IsEnabled = active && pending;
    }

    private void OnPresetChanged(object sender, SelectionChangedEventArgs args)
    {
        if (syncingEq || PresetCombo.SelectedItem is not ComboBoxItem { Tag: int preset })
            return;
        if (State.CurrentSnapshot.Eq?.Preset == preset)
            return;

        draftBands = null;
        State.SetEqualizer(preset, null);
    }

    private void OnBandChanged(int index, int value)
    {
        if (syncingEq || State.CurrentSnapshot.Eq is not { } eq)
            return;

        int clamped = Math.Clamp(value, -6, 6);
        draftBands ??= eq.Bands is { Length: 10 } b ? [.. b] : new int[10];
        if (draftBands[index] == clamped)
            return;

        draftBands[index] = clamped;
        UpdateBandLabel(index, clamped);
        UpdateCurveButtons(eq, draftBands, State.ActiveControls);
    }

    private void OnFlattenClicked(object sender, RoutedEventArgs args)
    {
        draftBands = new int[10];
        SyncEqualizer(State.CurrentSnapshot);
    }

    private void OnStartFromFlatClicked(object sender, RoutedEventArgs args)
    {
        draftBands = new int[10];
        SyncEqualizer(State.CurrentSnapshot);
    }

    private void OnDiscardClicked(object sender, RoutedEventArgs args)
    {
        draftBands = null;
        SyncEqualizer(State.CurrentSnapshot);
    }

    private void OnApplyCurveClicked(object sender, RoutedEventArgs args)
    {
        if (draftBands is { Length: 10 })
            State.SetEqualizer(CustomEqPreset, draftBands);
    }

    private void OnSpeakSensitivityChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && SpeakSensitivityCombo.SelectedIndex >= 0)
            State.SetSpeakSensitivity(SpeakSensitivityCombo.SelectedIndex);
    }

    private void OnSpeakResumeChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && SpeakResumeCombo.SelectedIndex >= 0)
            State.SetSpeakResume(SpeakResumeCombo.SelectedIndex);
    }

    private void OnSpatialUpmixChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && SpatialUpmixCombo.SelectedIndex >= 0)
            State.SetSpatialUpmix(SpatialUpmixCombo.SelectedIndex);
    }

    private void OnCinemaToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetCinema(CinemaSwitch.IsOn);
    }

    private void OnBackgroundMusicToggled(object sender, RoutedEventArgs args)
    {
        if (IsLoaded)
            State.SetBackgroundMusic(BackgroundMusicSwitch.IsOn);
    }

    private void OnBackgroundRoomChanged(object sender, SelectionChangedEventArgs args)
    {
        if (IsLoaded && BackgroundRoomCombo.SelectedIndex >= 0)
            State.SetBackgroundRoom(BackgroundRoomCombo.SelectedIndex);
    }
}
