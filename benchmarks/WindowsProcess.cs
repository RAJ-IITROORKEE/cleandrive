using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading.Tasks;

namespace CleanDriveBenchmark
{
    public static class WindowsProcess
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct MemoryCounters
        {
            public uint Size, PageFaultCount;
            public UIntPtr PeakWorkingSet, WorkingSet, QuotaPeakPagedPool,
                QuotaPagedPool, QuotaPeakNonPagedPool, QuotaNonPagedPool,
                PagefileUsage, PeakPagefileUsage;
        }

        [DllImport("psapi.dll", SetLastError = true)]
        private static extern bool GetProcessMemoryInfo(IntPtr handle, ref MemoryCounters counters, uint size);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool GetDiskFreeSpace(string root, out uint sectorsPerCluster,
            out uint bytesPerSector, out uint freeClusters, out uint totalClusters);

        public static long ClusterBytes(string volumeRoot)
        {
            uint sectors, bytes, free, total;
            if (!GetDiskFreeSpace(volumeRoot, out sectors, out bytes, out free, out total))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            return (long)sectors * bytes;
        }

        public sealed class Result
        {
            public double WallMilliseconds;
            public ulong PeakWorkingSetBytes;
            public int ExitCode;
            public byte[] Stdout, Stderr;
        }

        private static string Quote(string argument)
        {
            // All arguments are fixed literals or plain absolute Windows paths
            // to directories/files without a trailing separator. No shell.
            if (argument.Contains("\"") || argument.EndsWith("\\"))
                throw new ArgumentException("Unsupported process argument: " + argument);
            return "\"" + argument + "\"";
        }

        public static Result Measure(string exe, string[] args, string workDir, string tempDir)
        {
            var start = new ProcessStartInfo(exe, string.Join(" ", args.Select(Quote))) {
                WorkingDirectory = workDir, UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true
            };
            foreach (string name in new[] { "NODE_OPTIONS", "NODE_PATH", "NODE_V8_COVERAGE", "NODE_COMPILE_CACHE" })
                start.EnvironmentVariables.Remove(name);
            start.EnvironmentVariables["TEMP"] = tempDir;
            start.EnvironmentVariables["TMP"] = tempDir;
            using (var proc = new Process { StartInfo = start })
            using (var stdout = new MemoryStream())
            using (var stderr = new MemoryStream())
            {
                var clock = Stopwatch.StartNew();
                proc.Start();
                // Keep the native process handle alive after exit; the OS high
                // water mark is not dependent on polling a fast executable.
                IntPtr handle = proc.Handle;
                Task stdoutRead = proc.StandardOutput.BaseStream.CopyToAsync(stdout);
                Task stderrRead = proc.StandardError.BaseStream.CopyToAsync(stderr);
                if (!proc.WaitForExit(120000))
                {
                    if (!proc.HasExited) proc.Kill();
                    throw new TimeoutException("Scanner did not exit in 120 seconds: " + exe);
                }
                if (!Task.WaitAll(new[] { stdoutRead, stderrRead }, 5000))
                    throw new TimeoutException("Scanner output streams did not close: " + exe);
                clock.Stop();
                var counters = new MemoryCounters { Size = (uint)Marshal.SizeOf(typeof(MemoryCounters)) };
                if (!GetProcessMemoryInfo(handle, ref counters, counters.Size))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                return new Result {
                    ExitCode = proc.ExitCode, WallMilliseconds = clock.Elapsed.TotalMilliseconds,
                    PeakWorkingSetBytes = counters.PeakWorkingSet.ToUInt64(),
                    Stdout = stdout.ToArray(), Stderr = stderr.ToArray()
                };
            }
        }
    }
}
