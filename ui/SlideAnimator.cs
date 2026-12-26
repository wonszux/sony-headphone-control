// Shared slide-in / slide-out animation helper driven by CompositionTarget.Rendering.

using System.Diagnostics;
using Microsoft.UI.Xaml.Media;

namespace HeadphoneControl;

internal sealed class SlideAnimator
{
    private Action<double>? step;
    private Action? completed;
    private double durationMs;
    private bool easeOut;
    private long startTimestamp;

    internal bool IsRunning => step is not null;

    internal void Start(double durationMilliseconds, bool easeOut, Action<double> onProgress, Action onComplete)
    {
        Stop();
        durationMs = durationMilliseconds;
        this.easeOut = easeOut;
        step = onProgress;
        completed = onComplete;
        startTimestamp = 0;
        CompositionTarget.Rendering += OnRender;
    }

    internal void Stop()
    {
        if (step is null)
            return;

        CompositionTarget.Rendering -= OnRender;
        step = null;
        completed = null;
    }

    private void OnRender(object? sender, object args)
    {
        if (step is not { } onProgress)
            return;

        if (startTimestamp == 0)
            startTimestamp = Stopwatch.GetTimestamp();

        double progress = Stopwatch.GetElapsedTime(startTimestamp).TotalMilliseconds / durationMs;
        if (progress >= 1)
        {
            var finish = completed;
            Stop();
            finish?.Invoke();
            return;
        }

        double remaining = 1 - progress;
        double eased = easeOut
            ? 1 - remaining * remaining * remaining
            : progress * progress;
        onProgress(eased);
    }
}
