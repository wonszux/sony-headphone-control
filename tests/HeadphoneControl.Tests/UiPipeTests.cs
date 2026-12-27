using System.Collections.Concurrent;
using System.IO.Pipes;
using System.Text;
using System.Text.Json;
using Xunit;

namespace HeadphoneControl.Tests;

public sealed class UiPipeTests
{
    [Fact]
    public async Task TransfersRawJsonCommandsAndSnapshotsOverOsPipes()
    {
        using var serverOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var clientIn = new AnonymousPipeClientStream(PipeDirection.In, serverOut.ClientSafePipeHandle);
        using var clientOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var serverIn = new AnonymousPipeClientStream(PipeDirection.In, clientOut.ClientSafePipeHandle);

        var serverPipe = new UiPipe<UiRequest, UiMessage>(
            new StreamReader(serverIn, Encoding.UTF8),
            new StreamWriter(serverOut, new UTF8Encoding(false)));
        var clientPipe = new UiPipe<UiMessage, UiRequest>(
            new StreamReader(clientIn, Encoding.UTF8),
            new StreamWriter(clientOut, new UTF8Encoding(false)));

        var receivedRequest = new TaskCompletionSource<UiRequest>(TaskCreationOptions.RunContinuationsAsynchronously);
        var receivedMessage = new TaskCompletionSource<UiMessage>(TaskCreationOptions.RunContinuationsAsynchronously);
        Exception? serverErr = null;
        Exception? clientErr = null;

        var serverTask = serverPipe.RunAsync(req => receivedRequest.TrySetResult(req), err => serverErr = err);
        var clientTask = clientPipe.RunAsync(msg => receivedMessage.TrySetResult(msg), err => clientErr = err);

        var rawCommand = JsonSerializer.SerializeToElement(new { action = "set_noise_mode", mode = NoiseMode.Cancel }, CoreJson.Options);
        Assert.True(clientPipe.TrySend(new UiRequest(UiRequestKind.Core, Id: 7, Command: rawCommand, RefreshState: true)));

        var req = await receivedRequest.Task.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Equal(UiRequestKind.Core, req.Kind);
        Assert.Equal(7, req.Id);
        Assert.NotNull(req.Command);
        Assert.Equal("""{"action":"set_noise_mode","mode":"cancel"}""", req.Command.Value.GetRawText());

        var rawSnapshot = JsonSerializer.SerializeToElement(new { connection = "connected" }, CoreJson.Options);
        Assert.True(serverPipe.TrySend(new UiMessage(Snapshot: rawSnapshot, RequestId: 7)));

        var msg = await receivedMessage.Task.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Equal(7, msg.RequestId);
        Assert.NotNull(msg.Snapshot);
        Assert.Equal("connected", msg.Snapshot.Value.GetProperty("connection").GetString());

        clientPipe.Close();
        await Task.WhenAll(serverTask, clientTask).WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Null(serverErr);
        Assert.Null(clientErr);
    }

    [Fact]
    public async Task HandlesConcurrentWritesAndCloseWithoutChannelViolation()
    {
        using var serverOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var clientIn = new AnonymousPipeClientStream(PipeDirection.In, serverOut.ClientSafePipeHandle);
        using var clientOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var serverIn = new AnonymousPipeClientStream(PipeDirection.In, clientOut.ClientSafePipeHandle);

        var serverPipe = new UiPipe<UiRequest, UiMessage>(
            new StreamReader(serverIn, Encoding.UTF8),
            new StreamWriter(serverOut, new UTF8Encoding(false)));
        var clientPipe = new UiPipe<UiMessage, UiRequest>(
            new StreamReader(clientIn, Encoding.UTF8),
            new StreamWriter(clientOut, new UTF8Encoding(false)));

        var received = new ConcurrentBag<UiMessage>();
        var serverTask = serverPipe.RunAsync(_ => { }, _ => { });
        var clientTask = clientPipe.RunAsync(received.Add, _ => { });

        var writers = Enumerable.Range(0, 4).Select(i => Task.Run(() =>
        {
            for (int n = 0; n < 25; n++)
                serverPipe.TrySend(new UiMessage(ActionVersion: i * 100 + n));
        })).ToArray();

        await Task.Delay(5);
        serverPipe.Close();

        await Task.WhenAll(writers).WaitAsync(TimeSpan.FromSeconds(5));
        await Task.WhenAll(serverTask, clientTask).WaitAsync(TimeSpan.FromSeconds(5));
    }

    [Fact]
    public async Task ReportsJsonExceptionOnCorruptIncomingLine()
    {
        using var serverOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var clientIn = new AnonymousPipeClientStream(PipeDirection.In, serverOut.ClientSafePipeHandle);
        using var clientOut = new AnonymousPipeServerStream(PipeDirection.Out);
        using var serverIn = new AnonymousPipeClientStream(PipeDirection.In, clientOut.ClientSafePipeHandle);

        var clientPipe = new UiPipe<UiMessage, UiRequest>(
            new StreamReader(clientIn, Encoding.UTF8),
            new StreamWriter(clientOut, new UTF8Encoding(false)));

        Exception? reported = null;
        var run = clientPipe.RunAsync(_ => { }, err => reported = err);

        await using (var rawWriter = new StreamWriter(serverOut, new UTF8Encoding(false)))
        {
            await rawWriter.WriteLineAsync("{not valid json");
            await rawWriter.FlushAsync();
        }

        await run.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.IsType<JsonException>(reported);
    }
}
