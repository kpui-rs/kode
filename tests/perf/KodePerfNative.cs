// @author kongweiguang
// Window-scoped Win32 helpers, process CPU sampling, and high-resolution input latency loops
// for tests/perf/interaction.ps1. All input is posted to a specific HWND; no global input or
// cursor movement APIs are used.
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace KodePerf
{
    public sealed class LoopMeasurement
    {
        public double[] LatenciesMs;
        public double[] CpuPerIterationMs;
        public bool[] TimedOut;
        public bool[] PostFailed;
        public double CpuBeforeMs;
        public double CpuAfterMs;
        public double CpuTotalMs;
        public double WallMs;
        public int Iterations;
        public int TimeoutCount;
        public int PostFailCount;
    }

    public sealed class IdleMeasurement
    {
        public double WallMs;
        public double CpuMs;
        public double SingleCorePct;
    }

    public static class Native
    {
        [StructLayout(LayoutKind.Sequential)]
        public struct RECT
        {
            public int Left;
            public int Top;
            public int Right;
            public int Bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT
        {
            public int X;
            public int Y;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct FILETIME
        {
            public uint Low;
            public uint High;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct DEVMODE
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string dmDeviceName;
            public short dmSpecVersion;
            public short dmDriverVersion;
            public short dmSize;
            public short dmDriverExtra;
            public int dmFields;
            public int dmPositionX;
            public int dmPositionY;
            public int dmDisplayOrientation;
            public int dmDisplayFixedOutput;
            public short dmColor;
            public short dmDuplex;
            public short dmYResolution;
            public short dmTTOption;
            public short dmCollate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string dmFormName;
            public short dmLogPixels;
            public int dmBitsPerPel;
            public int dmPelsWidth;
            public int dmPelsHeight;
            public int dmDisplayFlags;
            public int dmDisplayFrequency;
            public int dmICMMethod;
            public int dmICMIntent;
            public int dmMediaType;
            public int dmDitherType;
            public int dmReserved1;
            public int dmReserved2;
            public int dmPanningWidth;
            public int dmPanningHeight;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct STARTUPINFO
        {
            public int cb;
            public string lpReserved;
            public string lpDesktop;
            public string lpTitle;
            public int dwX;
            public int dwY;
            public int dwXSize;
            public int dwYSize;
            public int dwXCountChars;
            public int dwYCountChars;
            public int dwFillAttribute;
            public int dwFlags;
            public short wShowWindow;
            public short cbReserved2;
            public IntPtr lpReserved2;
            public IntPtr hStdInput;
            public IntPtr hStdOutput;
            public IntPtr hStdError;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct PROCESS_INFORMATION
        {
            public IntPtr hProcess;
            public IntPtr hThread;
            public int dwProcessId;
            public int dwThreadId;
        }

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

        [DllImport("user32.dll")]
        public static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);

        [DllImport("user32.dll")]
        public static extern bool IsWindowVisible(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool IsWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool IsIconic(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);

        [DllImport("user32.dll")]
        public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);

        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowText(IntPtr hWnd, StringBuilder buffer, int maxCount);

        [DllImport("user32.dll")]
        public static extern bool PostMessage(IntPtr hWnd, uint message, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool ScreenToClient(IntPtr hWnd, ref POINT point);

        [DllImport("user32.dll")]
        public static extern bool ClientToScreen(IntPtr hWnd, ref POINT point);

        [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true, EntryPoint = "SendMessageTimeoutW")]
        public static extern IntPtr SendMessageTimeoutW(
            IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out IntPtr result);

        [DllImport("user32.dll")]
        public static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint desiredAccess);

        [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true, EntryPoint = "GetUserObjectInformationW")]
        private static extern bool GetUserObjectInformationW(
            IntPtr hObj, int index, StringBuilder info, int length, out int needed);

        [DllImport("user32.dll")]
        private static extern bool CloseDesktop(IntPtr desktop);

        [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, EntryPoint = "EnumDisplaySettingsW")]
        private static extern bool EnumDisplaySettings(string deviceName, int modeNum, ref DEVMODE devMode);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern IntPtr OpenProcess(uint access, bool inherit, int processId);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool CloseHandle(IntPtr handle);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetProcessTimes(
            IntPtr process, out FILETIME creation, out FILETIME exit, out FILETIME kernel, out FILETIME user);

        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true, EntryPoint = "CreateProcessW")]
        private static extern bool CreateProcessW(
            string applicationName,
            string commandLine,
            IntPtr processAttributes,
            IntPtr threadAttributes,
            bool inheritHandles,
            uint creationFlags,
            IntPtr environment,
            string currentDirectory,
            ref STARTUPINFO startupInfo,
            out PROCESS_INFORMATION processInformation);

        public sealed class SpawnedProcess
        {
            public int ProcessId;
        }

        /// <summary>
        /// Spawns a GUI process with STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE so the launcher
        /// never steals foreground focus from the user's active window.
        /// </summary>
        public static SpawnedProcess CreateProcessNoActivate(string fileName, string[] arguments)
        {
            var commandLine = new StringBuilder();
            commandLine.Append('"').Append(fileName.Replace("\"", "\\\"")).Append('"');
            if (arguments != null)
            {
                foreach (string argument in arguments)
                {
                    commandLine.Append(' ');
                    if (argument.Length == 0 || argument.IndexOfAny(new[] { ' ', '\t', '"' }) >= 0)
                    {
                        commandLine.Append('"').Append(argument.Replace("\"", "\\\"")).Append('"');
                    }
                    else
                    {
                        commandLine.Append(argument);
                    }
                }
            }
            var startup = new STARTUPINFO();
            startup.cb = Marshal.SizeOf(typeof(STARTUPINFO));
            startup.dwFlags = 0x00000001; // STARTF_USESHOWWINDOW
            startup.wShowWindow = 4; // SW_SHOWNOACTIVATE
            PROCESS_INFORMATION info;
            bool ok = CreateProcessW(
                fileName,
                commandLine.ToString(),
                IntPtr.Zero,
                IntPtr.Zero,
                false,
                0,
                IntPtr.Zero,
                null,
                ref startup,
                out info);
            if (!ok)
            {
                int error = Marshal.GetLastWin32Error();
                throw new System.ComponentModel.Win32Exception(error, "CreateProcessW failed for " + fileName);
            }
            CloseHandle(info.hThread);
            CloseHandle(info.hProcess);
            var spawned = new SpawnedProcess();
            spawned.ProcessId = info.dwProcessId;
            return spawned;
        }

        public static IntPtr MakeLParam(int x, int y)
        {
            return (IntPtr)((y << 16) | (x & 0xFFFF));
        }

        /// <summary>Builds the signed 16-bit screen-coordinate lParam used by WM_MOUSEWHEEL.</summary>
        public static long MakeWheelLParam(int screenX, int screenY)
        {
            long low = (uint)(ushort)(short)screenX;
            long high = (uint)(ushort)(short)screenY;
            return (high << 16) | low;
        }

        public static string GetTitle(IntPtr hWnd)
        {
            var buffer = new StringBuilder(512);
            int length = GetWindowText(hWnd, buffer, buffer.Capacity);
            return length <= 0 ? string.Empty : buffer.ToString();
        }

        public static IntPtr FindMainWindow(uint processId)
        {
            IntPtr found = IntPtr.Zero;
            EnumWindows(delegate(IntPtr hWnd, IntPtr lParam)
            {
                uint owner;
                GetWindowThreadProcessId(hWnd, out owner);
                if (owner != processId || !IsWindowVisible(hWnd))
                {
                    return true;
                }
                RECT rect;
                if (!GetWindowRect(hWnd, out rect))
                {
                    return true;
                }
                if ((rect.Right - rect.Left) > 200 && (rect.Bottom - rect.Top) > 150)
                {
                    found = hWnd;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }

        /// <summary>Returns true when the interactive input desktop is the normal "Default" desktop.</summary>
        public static bool IsInputDesktopDefault()
        {
            IntPtr desktop = OpenInputDesktop(0, false, 0x0001); // DESKTOP_READOBJECTS
            if (desktop == IntPtr.Zero)
            {
                return false;
            }
            try
            {
                var name = new StringBuilder(256);
                int needed;
                if (!GetUserObjectInformationW(desktop, 2, name, name.Capacity * 2, out needed))
                {
                    return false;
                }
                return string.Equals(name.ToString(), "Default", StringComparison.OrdinalIgnoreCase);
            }
            finally
            {
                CloseDesktop(desktop);
            }
        }

        /// <summary>Reads the current display refresh rate in Hz, or 0 when unavailable.</summary>
        public static int GetRefreshRateHz()
        {
            try
            {
                var mode = new DEVMODE();
                mode.dmSize = (short)Marshal.SizeOf(typeof(DEVMODE));
                if (!EnumDisplaySettings(null, -1, ref mode))
                {
                    return 0;
                }
                return mode.dmDisplayFrequency > 1 ? mode.dmDisplayFrequency : 0;
            }
            catch
            {
                return 0;
            }
        }

        private static double FileTimeToMs(FILETIME ft)
        {
            ulong value = ((ulong)ft.High << 32) | ft.Low;
            return value / 10000.0;
        }

        /// <summary>Returns kernel + user CPU time for the process in milliseconds.</summary>
        public static double GetProcessCpuMs(IntPtr process)
        {
            FILETIME creation, exit, kernel, user;
            if (!GetProcessTimes(process, out creation, out exit, out kernel, out user))
            {
                int error = Marshal.GetLastWin32Error();
                throw new System.ComponentModel.Win32Exception(error, "GetProcessTimes failed");
            }
            return FileTimeToMs(kernel) + FileTimeToMs(user);
        }

        /// <summary>
        /// Posts one window-scoped input message per iteration, waits a precise microsecond delay,
        /// and measures UI-thread response latency via SendMessageTimeoutW(WM_NULL). No global
        /// keyboard/mouse state is touched and no user cursor is moved.
        /// </summary>
        public static LoopMeasurement PostInputLoop(
            IntPtr hwnd,
            uint message,
            uint[] wParams,
            long[] lParams,
            int waitUs,
            uint timeoutMs,
            IntPtr processHandle)
        {
            int count = wParams.Length;
            if (lParams.Length != count)
            {
                throw new ArgumentException("wParams and lParams must have equal length");
            }
            var result = new LoopMeasurement();
            result.Iterations = count;
            result.LatenciesMs = new double[count];
            result.CpuPerIterationMs = new double[count];
            result.TimedOut = new bool[count];
            result.PostFailed = new bool[count];

            var wall = Stopwatch.StartNew();
            result.CpuBeforeMs = GetProcessCpuMs(processHandle);
            double prevCpu = result.CpuBeforeMs;
            long freq = Stopwatch.Frequency;
            long waitTicks = (long)waitUs * freq / 1000000L;

            for (int i = 0; i < count; i++)
            {
                bool posted = PostMessage(hwnd, message, (IntPtr)wParams[i], (IntPtr)lParams[i]);
                if (!posted)
                {
                    result.PostFailed[i] = true;
                    result.PostFailCount++;
                }
                // Precise short wait via spin so Windows default 15.6ms timer granularity does
                // not silently stretch the intended 2ms delay.
                long deadline = Stopwatch.GetTimestamp() + waitTicks;
                while (Stopwatch.GetTimestamp() < deadline)
                {
                    Thread.SpinWait(16);
                }
                IntPtr outResult;
                var sendSw = Stopwatch.StartNew();
                IntPtr ok = SendMessageTimeoutW(hwnd, 0, IntPtr.Zero, IntPtr.Zero, 0x0002, timeoutMs, out outResult);
                sendSw.Stop();
                result.LatenciesMs[i] = sendSw.Elapsed.TotalMilliseconds;
                if (ok == IntPtr.Zero)
                {
                    result.TimedOut[i] = true;
                    result.TimeoutCount++;
                }
                double nowCpu = GetProcessCpuMs(processHandle);
                result.CpuPerIterationMs[i] = Math.Max(0.0, nowCpu - prevCpu);
                prevCpu = nowCpu;
            }

            result.CpuAfterMs = prevCpu;
            result.CpuTotalMs = Math.Max(0.0, result.CpuAfterMs - result.CpuBeforeMs);
            wall.Stop();
            result.WallMs = wall.Elapsed.TotalMilliseconds;
            return result;
        }

        /// <summary>
        /// Posts a window-scoped hover pair per iteration: WM_MOUSEMOVE to a tree row followed by
        /// WM_MOUSELEAVE, waits a precise microsecond delay, and measures UI-thread response
        /// latency via SendMessageTimeoutW(WM_NULL). Pairing the row hover with an explicit
        /// WM_MOUSELEAVE keeps hover state transitions deterministic regardless of where the
        /// user's real cursor happens to be (synthetic PostMessage does not move the real cursor,
        /// so TrackMouseEvent may otherwise emit WM_MOUSELEAVE only when the real cursor is
        /// outside the window).
        /// </summary>
        public static LoopMeasurement PostHoverPairLoop(
            IntPtr hwnd,
            long[] rowLParams,
            int waitUs,
            uint timeoutMs,
            IntPtr processHandle)
        {
            int count = rowLParams.Length;
            var result = new LoopMeasurement();
            result.Iterations = count;
            result.LatenciesMs = new double[count];
            result.CpuPerIterationMs = new double[count];
            result.TimedOut = new bool[count];
            result.PostFailed = new bool[count];

            var wall = Stopwatch.StartNew();
            result.CpuBeforeMs = GetProcessCpuMs(processHandle);
            double prevCpu = result.CpuBeforeMs;
            long freq = Stopwatch.Frequency;
            long waitTicks = (long)waitUs * freq / 1000000L;

            for (int i = 0; i < count; i++)
            {
                bool postedRow = PostMessage(hwnd, 0x0200, IntPtr.Zero, (IntPtr)rowLParams[i]);
                bool postedLeave = PostMessage(hwnd, 0x02A3, IntPtr.Zero, IntPtr.Zero);
                if (!postedRow || !postedLeave)
                {
                    result.PostFailed[i] = true;
                    result.PostFailCount++;
                }
                long deadline = Stopwatch.GetTimestamp() + waitTicks;
                while (Stopwatch.GetTimestamp() < deadline)
                {
                    Thread.SpinWait(16);
                }
                IntPtr outResult;
                var sendSw = Stopwatch.StartNew();
                IntPtr ok = SendMessageTimeoutW(hwnd, 0, IntPtr.Zero, IntPtr.Zero, 0x0002, timeoutMs, out outResult);
                sendSw.Stop();
                result.LatenciesMs[i] = sendSw.Elapsed.TotalMilliseconds;
                if (ok == IntPtr.Zero)
                {
                    result.TimedOut[i] = true;
                    result.TimeoutCount++;
                }
                double nowCpu = GetProcessCpuMs(processHandle);
                result.CpuPerIterationMs[i] = Math.Max(0.0, nowCpu - prevCpu);
                prevCpu = nowCpu;
            }

            result.CpuAfterMs = prevCpu;
            result.CpuTotalMs = Math.Max(0.0, result.CpuAfterMs - result.CpuBeforeMs);
            wall.Stop();
            result.WallMs = wall.Elapsed.TotalMilliseconds;
            return result;
        }

        /// <summary>Measures total process CPU consumed over a wall-clock idle window.</summary>
        public static IdleMeasurement MeasureIdle(IntPtr processHandle, int durationMs)
        {
            var sw = Stopwatch.StartNew();
            double cpu0 = GetProcessCpuMs(processHandle);
            while (sw.ElapsedMilliseconds < durationMs)
            {
                int remaining = durationMs - (int)sw.ElapsedMilliseconds;
                Thread.Sleep(remaining > 20 ? 20 : Math.Max(1, remaining));
            }
            sw.Stop();
            double cpu1 = GetProcessCpuMs(processHandle);
            var result = new IdleMeasurement();
            result.WallMs = sw.Elapsed.TotalMilliseconds;
            result.CpuMs = Math.Max(0.0, cpu1 - cpu0);
            result.SingleCorePct = result.WallMs > 0.0 ? 100.0 * result.CpuMs / result.WallMs : 0.0;
            return result;
        }
    }
}
