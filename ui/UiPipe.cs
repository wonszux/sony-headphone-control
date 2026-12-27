using System.Text.Json;
using System.Threading.Channels;

namespace HeadphoneControl;

internal enum UiRequestKind { Core, Retire, Quit }

internal sealed record UiRequest(
    UiRequestKind Kind,
    int Id = 0,
    JsonElement? Command = null,
    bool RefreshState = false,
    long ActionVersion = 0,
    MainWindowPlacement? Placement = null);

internal sealed record UiMessage(
    JsonElement? Snapshot = null,
    string[]? Actions = null,
    long ActionVersion = 0,
    MainWindowPlacement? Placement = null,
    int RequestId = 0,
    CoreReply? Reply = null,
    bool RetireAccepted = false);

internal sealed record MainWindowPlacement(string Page, int X, int Y, int Width, int Height, bool Maximized);

// Each end has one reader loop and one writer loop over private redirected standard handles.
internal sealed class UiPipe<TIncoming, TOutgoing>(StreamReader input, StreamWriter output)
    where TIncoming : class
    where TOutgoing : class
{
    private readonly Channel<TOutgoing> outgoing = Channel.CreateBounded<TOutgoing>(
        new BoundedChannelOptions(128) { SingleReader = true });

    internal bool TrySend(TOutgoing message) => outgoing.Writer.TryWrite(message);
    internal void Close() => outgoing.Writer.TryComplete();

    internal async Task RunAsync(Action<TIncoming> receive, Action<Exception?> disconnected)
    {
        using var cancel = new CancellationTokenSource();
        Task reader = ReadAsync(receive, cancel.Token);
        Task writer = WriteAsync(cancel.Token);
        Exception? error = null;
        try
        {
            await (await Task.WhenAny(reader, writer).ConfigureAwait(false)).ConfigureAwait(false);
        }
        catch (Exception ex) when (ex is IOException or JsonException or InvalidOperationException)
        {
            error = ex;
        }
        finally
        {
            Close();
            cancel.Cancel();
            // Close both ends so the other process sees EOF even if it is blocked
            // on a synchronous read from a redirected Windows handle.
            input.Dispose();
            output.BaseStream.Dispose();
            disconnected(error);
            try { await Task.WhenAll(reader, writer).ConfigureAwait(false); }
            catch (Exception ex) when (ex is IOException or JsonException or InvalidOperationException or OperationCanceledException) { }
        }
    }

    private async Task ReadAsync(Action<TIncoming> receive, CancellationToken token)
    {
        while (await input.ReadLineAsync(token).ConfigureAwait(false) is { } line)
        {
            receive(JsonSerializer.Deserialize<TIncoming>(line, CoreJson.Options)
                ?? throw new JsonException("The UI pipe received an empty message."));
        }
    }

    private async Task WriteAsync(CancellationToken token)
    {
        await foreach (TOutgoing message in outgoing.Reader.ReadAllAsync(token).ConfigureAwait(false))
        {
            string line = JsonSerializer.Serialize(message, CoreJson.Options);
            await output.WriteLineAsync(line.AsMemory(), token).ConfigureAwait(false);
            await output.FlushAsync(token).ConfigureAwait(false);
        }
    }
}
