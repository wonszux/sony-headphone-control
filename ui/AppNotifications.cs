using Microsoft.UI.Dispatching;
using Microsoft.Windows.AppNotifications;
using Microsoft.Windows.AppNotifications.Builder;

namespace HeadphoneControl;

internal sealed class AppNotifications
{
    private readonly DispatcherQueue dispatcher;
    private readonly Action openMain;
    private bool registered;

    internal AppNotifications(DispatcherQueue dispatcher, Action openMain)
    {
        this.dispatcher = dispatcher;
        this.openMain = openMain;
    }

    internal void Register()
    {
        if (registered || !AppNotificationManager.IsSupported())
            return;

        try
        {
            AppNotificationManager.Default.NotificationInvoked += OnNotificationInvoked;
            AppNotificationManager.Default.Register();
            registered = true;
        }
        catch
        {
            registered = false;
        }
    }

    internal void Show(string title, string body, bool sound)
    {
        if (registered)
        {
            try
            {
                var builder = new AppNotificationBuilder()
                    .AddText(title)
                    .AddText(body)
                    .AddArgument("action", "open");
                if (!sound)
                    builder.MuteAudio();

                AppNotificationManager.Default.Show(builder.BuildNotification());
                return;
            }
            catch
            {
                // Fall back to tray balloon notification if Action Center registration is unavailable.
            }
        }

        Native.Run(new { action = "tray_notify", title, body, sound });
    }

    internal void Unregister()
    {
        if (!registered)
            return;

        registered = false;
        try
        {
            AppNotificationManager.Default.NotificationInvoked -= OnNotificationInvoked;
            AppNotificationManager.Default.Unregister();
        }
        catch
        {
            // Ignore shutdown cleanup errors.
        }
    }

    private void OnNotificationInvoked(AppNotificationManager sender, AppNotificationActivatedEventArgs args)
    {
        dispatcher.TryEnqueue(() => openMain());
    }
}
