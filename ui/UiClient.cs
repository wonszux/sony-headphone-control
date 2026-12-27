using System.Text;
using System.Text.Json;
using Microsoft.UI.Dispatching;

namespace HeadphoneControl;

internal sealed class UiClient
{
    private readonly UiPipe<UiMessage, UiRequest> pipe = new(
        new StreamReader(Console.OpenStandardInput(), Encoding.UTF8),
        new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)));
    private readonly Dictionary<int, TaskCompletionSource<UiMessage>> requests = [];
    private Action? onRequestDrained;
    private int requestId;

    internal Snapshot? CurrentSnapshot { get; private set; }
    internal bool HasPendingRequests => requests.Count > 0;

    internal void Start(
        DispatcherQueue dispatcher,
        Action<UiMessage> update,
        Action<Exception?> disconnected,
        Action? onRequestDrained = null)
    {
        this.onRequestDrained = onRequestDrained;
        _ = Task.Run(() => pipe.RunAsync(
            message => dispatcher.TryEnqueue(() => Receive(message, update)),
            error => dispatcher.TryEnqueue(() =>
            {
                foreach (var request in requests.Values)
                    request.TrySetException(new InvalidOperationException("Headphone Control's tray connection has closed."));
                disconnected(error);
            })));
    }

    internal async Task<T> CallAsync<T>(object command, bool refresh = false)
    {
        var payload = JsonSerializer.SerializeToElement(command, CoreJson.Options);
        var response = await RequestAsync(new UiRequest(UiRequestKind.Core, Command: payload, RefreshState: refresh));
        return (response.Reply ?? throw new InvalidOperationException("The tray did not return a command result.")).Read<T>();
    }

    internal async Task RunAsync(object command) => _ = await CallAsync<JsonElement>(command, refresh: true);

    internal void Post(object command) => Send(new UiRequest(UiRequestKind.Core,
        Command: JsonSerializer.SerializeToElement(command, CoreJson.Options)));

    internal void Quit() => Send(new UiRequest(UiRequestKind.Quit));

    internal async Task<bool> RetireAsync(long actionVersion, MainWindowPlacement? placement)
    {
        var response = await RequestAsync(new UiRequest(UiRequestKind.Retire,
            ActionVersion: actionVersion, Placement: placement));
        return response.RetireAccepted;
    }

    internal void Close() => pipe.Close();

    private void Receive(UiMessage message, Action<UiMessage> update)
    {
        if (message.Snapshot is { } rawSnapshot)
            CurrentSnapshot = rawSnapshot.Deserialize<Snapshot>(CoreJson.Options)
                ?? throw new JsonException("The tray returned an empty snapshot.");

        if (message.RequestId == 0)
            update(message);
        else if (requests.TryGetValue(message.RequestId, out var request))
            request.TrySetResult(message);
    }

    private async Task<UiMessage> RequestAsync(UiRequest request)
    {
        int id = ++requestId;
        var completion = new TaskCompletionSource<UiMessage>(TaskCreationOptions.RunContinuationsAsynchronously);
        requests.Add(id, completion);
        try
        {
            if (!Send(request with { Id = id }))
                throw new InvalidOperationException("Could not send a command to Headphone Control's tray.");

            return await completion.Task.WaitAsync(TimeSpan.FromSeconds(8));
        }
        catch (TimeoutException error)
        {
            throw new InvalidOperationException("Headphone Control's tray did not respond.", error);
        }
        finally
        {
            requests.Remove(id);
            if (requests.Count == 0)
                onRequestDrained?.Invoke();
        }
    }

    private bool Send(UiRequest message)
    {
        if (pipe.TrySend(message))
            return true;

        pipe.Close();
        return false;
    }
}
