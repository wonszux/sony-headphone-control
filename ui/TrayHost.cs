using System.Collections.Concurrent;
using System.ComponentModel;
using System.Diagnostics;
using System.Text;
using System.Text.Json;

namespace HeadphoneControl;

// The tray thread owns the native core, even while the frontend is absent.
internal sealed class TrayHost(uint threadId) : IDisposable
{
    internal const uint Message = 0x8011;

    private readonly ConcurrentQueue<FrontendEvent> incoming = new();
    private readonly List<string> pendingActions = [];
    private readonly ChildProcessJob? childJob = ChildProcessJob.TryCreate();
    private Frontend? frontend;
    private MainWindowPlacement? placement;
    private long actionVersion;
    private int wakeQueued;

    internal void OpenMainWindow() => SendActions(["open_main"], stateChanged: false);

    internal bool Drain()
    {
        var changes = Native.Call<DrainResult>(new { action = "drain" });
        if (changes.Actions.Contains("quit"))
            return false;

        SendActions(changes.Actions, changes.StateChanged);
        return true;
    }

    internal bool HandleFrontend()
    {
        Interlocked.Exchange(ref wakeQueued, 0);
        while (incoming.TryDequeue(out var message))
        {
            if (message.Source != frontend)
                continue;

            if (message.Exited)
            {
                RemoveFrontend();
                if (pendingActions.Count != 0)
                {
                    string[] actions = [.. pendingActions];
                    pendingActions.Clear();
                    SendActions(actions, stateChanged: false);
                }
            }
            else if (message.Request is { } request)
            {
                if (request.Kind == UiRequestKind.Quit)
                    return false;

                if (request.Kind == UiRequestKind.Retire)
                    HandleRetirement(message.Source, request);
                else
                    ExecuteCommand(message.Source, request);
            }
            else
            {
                if (!message.Source.Retiring && message.Error is { } error)
                    Program.LogCrash("Frontend connection", error);
                BeginRetirement(message.Source);
            }
        }
        return true;
    }

    private void SendActions(string[] actions, bool stateChanged)
    {
        bool opensWindow = actions.Any(OpensWindow);
        if (frontend is null)
        {
            if (!opensWindow)
                return;
            try
            {
                frontend = StartFrontend();
            }
            catch (Exception error) when (error is InvalidOperationException or Win32Exception)
            {
                Program.LogCrash("Start frontend", error);
                _ = Task.Run(() => Native.ShowStartupError(error.Message));
                return;
            }
        }

        if (frontend.Retiring)
        {
            pendingActions.AddRange(actions.Where(OpensWindow));
            return;
        }

        if (opensWindow)
        {
            actionVersion++;
            Native.AllowSetForegroundWindow((uint)frontend.Process.Id);
        }

        if (!stateChanged && actions.Length == 0)
            return;

        JsonElement? snapshot = stateChanged || opensWindow ? ReadSnapshot() : null;
        if (!frontend.Pipe.TrySend(new UiMessage(snapshot, actions, actionVersion, placement)))
        {
            pendingActions.AddRange(actions.Where(OpensWindow));
            BeginRetirement(frontend);
        }
    }

    private static bool OpensWindow(string action) =>
        action is "open_main" or "toggle" or "toggle_activate" or "context_menu";

    private Frontend StartFrontend()
    {
        var start = new ProcessStartInfo(Environment.ProcessPath!, Program.FrontendArgument)
        {
            UseShellExecute = false,
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            StandardInputEncoding = new UTF8Encoding(false),
            StandardOutputEncoding = Encoding.UTF8,
            CreateNoWindow = true,
        };
        var process = Process.Start(start) ?? throw new InvalidOperationException("Could not start Headphone Control's window.");
        try
        {
            _ = childJob?.Assign(process);
            Native.Run(new { action = "set_frontend", process_id = process.Id });

            var session = new Frontend(
                process,
                new UiPipe<UiRequest, UiMessage>(process.StandardOutput, process.StandardInput),
                new CancellationTokenSource());
            process.Exited += (_, _) => Post(new FrontendEvent(session, Exited: true));
            process.EnableRaisingEvents = true;
            _ = Task.Run(() => session.Pipe.RunAsync(
                request => Post(new FrontendEvent(session, Request: request)),
                error => Post(new FrontendEvent(session, Error: error))));
            return session;
        }
        catch
        {
            try { if (!process.HasExited) process.Kill(); }
            catch (InvalidOperationException) { }
            process.Dispose();
            throw;
        }
    }

    private static void ExecuteCommand(Frontend session, UiRequest request)
    {
        if (session.Retiring || request.Command is not { } command)
            return;

        CoreReply reply = Native.Execute(command.GetRawText());
        if (request.Id == 0)
            return;

        JsonElement? snapshot = request.RefreshState ? ReadSnapshot() : null;
        if (!session.Pipe.TrySend(new UiMessage(snapshot, RequestId: request.Id, Reply: reply)))
            BeginRetirement(session);
    }

    private void HandleRetirement(Frontend session, UiRequest request)
    {
        if (session.Retiring)
            return;

        bool accept = request.ActionVersion == actionVersion;
        if (!session.Pipe.TrySend(new UiMessage(RequestId: request.Id, RetireAccepted: accept)))
        {
            BeginRetirement(session);
            return;
        }

        if (accept)
        {
            placement = request.Placement ?? placement;
            BeginRetirement(session);
        }
    }

    private static JsonElement ReadSnapshot() => Native.Call<JsonElement>(new { action = "snapshot" });

    private void Post(FrontendEvent message)
    {
        incoming.Enqueue(message);
        if (Interlocked.Exchange(ref wakeQueued, 1) == 0 &&
            !Native.PostThreadMessageW(threadId, Message, 0, 0))
            Interlocked.Exchange(ref wakeQueued, 0);
    }

    private static void BeginRetirement(Frontend session)
    {
        if (session.Retiring)
            return;

        session.Retiring = true;
        session.Pipe.Close();
        _ = StopUnresponsiveFrontendAsync(session);
    }

    private static async Task StopUnresponsiveFrontendAsync(Frontend session)
    {
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(session.Lifetime.Token);
            timeout.CancelAfter(TimeSpan.FromSeconds(4));
            await session.Process.WaitForExitAsync(timeout.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!session.Lifetime.IsCancellationRequested)
        {
            try
            {
                if (!session.Process.HasExited)
                    session.Process.Kill();
            }
            catch (Exception error) when (error is InvalidOperationException or ObjectDisposedException)
            {
                // The process exited or was disposed concurrently.
            }
            catch (Win32Exception error)
            {
                Program.LogCrash("Stop frontend", error);
            }
        }
        catch (Exception error) when (error is OperationCanceledException or InvalidOperationException or ObjectDisposedException)
        {
            // Frontend already exited and was cleaned up.
        }
    }

    private void RemoveFrontend()
    {
        if (frontend is not { } session)
            return;

        frontend = null;
        session.Lifetime.Cancel();
        session.Pipe.Close();
        session.Process.Dispose();
        session.Lifetime.Dispose();
        Native.Run(new { action = "set_frontend", process_id = 0 });
        Native.TrimWorkingSet();
    }

    public void Dispose()
    {
        if (frontend is { } session)
        {
            session.Pipe.Close();
            if (!session.Process.WaitForExit(2000))
            {
                try { session.Process.Kill(); }
                catch (InvalidOperationException) { }
                session.Process.WaitForExit(1000);
            }
            RemoveFrontend();
        }
        childJob?.Dispose();
    }

    private sealed record Frontend(
        Process Process,
        UiPipe<UiRequest, UiMessage> Pipe,
        CancellationTokenSource Lifetime)
    {
        public bool Retiring { get; set; }
    }

    private sealed record FrontendEvent(Frontend Source, UiRequest? Request = null,
        bool Exited = false, Exception? Error = null);
}
