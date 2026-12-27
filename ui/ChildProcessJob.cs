// Windows Job Object wrapper that ties child process lifetime to the parent handle.
// Kept free of WinRT/WinUI references so the persistent tray process never loads WinUI.

using System.Diagnostics;
using System.Runtime.InteropServices;

namespace HeadphoneControl;

internal sealed partial class ChildProcessJob : IDisposable
{
    private const int ExtendedLimitInfoClass = 9;
    private const uint JobObjectLimitKillOnJobClose = 0x00002000;

    private nint handle;

    private ChildProcessJob(nint handle) => this.handle = handle;

    internal static ChildProcessJob? TryCreate()
    {
        nint job = CreateJobObjectW(0, 0);
        if (job == 0)
            return null;

        var limits = new JobObjectExtendedLimitInformation
        {
            BasicLimitInformation = new JobObjectBasicLimitInformation
            {
                LimitFlags = JobObjectLimitKillOnJobClose
            }
        };

        if (!SetInformationJobObject(job, ExtendedLimitInfoClass, in limits,
            (uint)Marshal.SizeOf<JobObjectExtendedLimitInformation>()))
        {
            CloseHandle(job);
            return null;
        }

        return new ChildProcessJob(job);
    }

    internal bool Assign(Process process)
    {
        nint job = handle;
        return job != 0 && AssignProcessToJobObject(job, process.Handle);
    }

    public void Dispose()
    {
        nint job = Interlocked.Exchange(ref handle, 0);
        if (job != 0)
            CloseHandle(job);
    }

    [LibraryImport("kernel32.dll")]
    private static partial nint CreateJobObjectW(nint attributes, nint name);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetInformationJobObject(
        nint job,
        int infoClass,
        in JobObjectExtendedLimitInformation info,
        uint length);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool AssignProcessToJobObject(nint job, nint process);

    [LibraryImport("kernel32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool CloseHandle(nint objectHandle);

    [StructLayout(LayoutKind.Sequential)]
    private struct JobObjectBasicLimitInformation
    {
        public long PerProcessUserTimeLimit;
        public long PerJobUserTimeLimit;
        public uint LimitFlags;
        public nuint MinimumWorkingSetSize;
        public nuint MaximumWorkingSetSize;
        public uint ActiveProcessLimit;
        public nuint Affinity;
        public uint PriorityClass;
        public uint SchedulingClass;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct IoCounters
    {
        public ulong ReadOperationCount;
        public ulong WriteOperationCount;
        public ulong OtherOperationCount;
        public ulong ReadTransferCount;
        public ulong WriteTransferCount;
        public ulong OtherTransferCount;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct JobObjectExtendedLimitInformation
    {
        public JobObjectBasicLimitInformation BasicLimitInformation;
        public IoCounters IoInfo;
        public nuint ProcessMemoryLimit;
        public nuint JobMemoryLimit;
        public nuint PeakProcessMemoryUsed;
        public nuint PeakJobMemoryUsed;
    }
}
