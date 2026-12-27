using System.Diagnostics;
using Xunit;

namespace HeadphoneControl.Tests;

public sealed class ChildProcessJobTests
{
    [Fact]
    public void DisposingJobTerminatesAssignedChildProcess()
    {
        using var job = ChildProcessJob.TryCreate();
        Assert.NotNull(job);

        using var process = Process.Start(new ProcessStartInfo("cmd.exe", "/c ping -n 30 127.0.0.1 > nul")
        {
            UseShellExecute = false,
            CreateNoWindow = true,
        });
        Assert.NotNull(process);

        try
        {
            Assert.True(job.Assign(process));
            Assert.False(process.HasExited);

            job.Dispose();
            // Idempotent dispose must not throw.
            job.Dispose();

            Assert.True(process.WaitForExit(3000), "Child process outlived its Job Object.");
        }
        finally
        {
            if (!process.HasExited)
            {
                try { process.Kill(entireProcessTree: true); }
                catch (InvalidOperationException) { }
            }
        }
    }
}
