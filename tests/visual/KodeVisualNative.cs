// @author kongweiguang
// Window-scoped Win32 helpers and fast BGRA pixel statistics for tests/visual/capture.ps1.
using System;
using System.Runtime.InteropServices;
using System.Text;

namespace KodeVisual
{
    public sealed class DiffResult
    {
        public int DiffPixels;
        public int TotalPixels;
        public int MaxChannelDelta;
        public long SumAbsDelta;
        public int MinX = -1;
        public int MinY = -1;
        public int MaxX = -1;
        public int MaxY = -1;

        public double MeanAbsDelta
        {
            get { return TotalPixels == 0 ? 0.0 : (double)SumAbsDelta / (TotalPixels * 3.0); }
        }

        public double DiffPercent
        {
            get { return TotalPixels == 0 ? 0.0 : 100.0 * DiffPixels / TotalPixels; }
        }
    }

    public sealed class PixelStats
    {
        public int DistinctColors;
        public int MinLuma;
        public int MaxLuma;
        public double MeanLuma;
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
        public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);

        [DllImport("user32.dll")]
        public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);

        [DllImport("user32.dll")]
        public static extern uint GetDpiForWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern int GetWindowText(IntPtr hWnd, StringBuilder buffer, int maxCount);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern bool PostMessage(IntPtr hWnd, uint message, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll")]
        public static extern bool ScreenToClient(IntPtr hWnd, ref POINT point);

        [DllImport("user32.dll")]
        public static extern bool ClientToScreen(IntPtr hWnd, ref POINT point);

        [DllImport("user32.dll")]
        public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);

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

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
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

        [DllImport("kernel32.dll")]
        private static extern bool CloseHandle(IntPtr handle);

        public sealed class SpawnedProcess
        {
            public int ProcessId;
        }

        /// <summary>
        /// Spawns a GUI process with STARTF_USESHOWWINDOW/SW_SHOWNOACTIVATE so its first
        /// ShowWindow call never steals foreground focus from the user's active window.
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

        public static DiffResult CompareBgra(byte[] left, byte[] right, int width, int height, int stride)
        {
            var result = new DiffResult();
            result.TotalPixels = width * height;
            if (left == null || right == null || left.Length < stride * height || right.Length < stride * height)
            {
                result.DiffPixels = result.TotalPixels;
                result.MaxChannelDelta = 255;
                return result;
            }
            for (int y = 0; y < height; y++)
            {
                int row = y * stride;
                for (int x = 0; x < width; x++)
                {
                    int index = row + x * 4;
                    int db = Math.Abs(left[index] - right[index]);
                    int dg = Math.Abs(left[index + 1] - right[index + 1]);
                    int dr = Math.Abs(left[index + 2] - right[index + 2]);
                    int max = Math.Max(db, Math.Max(dg, dr));
                    if (max == 0)
                    {
                        continue;
                    }
                    result.DiffPixels++;
                    result.SumAbsDelta += db + dg + dr;
                    if (max > result.MaxChannelDelta)
                    {
                        result.MaxChannelDelta = max;
                    }
                    if (result.MinX < 0 || x < result.MinX) result.MinX = x;
                    if (result.MinY < 0 || y < result.MinY) result.MinY = y;
                    if (x > result.MaxX) result.MaxX = x;
                    if (y > result.MaxY) result.MaxY = y;
                }
            }
            return result;
        }

        public static PixelStats GetPixelStats(byte[] pixels, int width, int height, int stride, int step)
        {
            return GetRegionStats(pixels, width, height, stride, 0, 0, width, height, step);
        }

        public static PixelStats GetRegionStats(byte[] pixels, int width, int height, int stride, int regionX, int regionY, int regionWidth, int regionHeight, int step)
        {
            var stats = new PixelStats();
            if (pixels == null || pixels.Length < stride * height)
            {
                return stats;
            }
            if (step < 1) step = 1;
            int startX = Math.Max(0, Math.Min(regionX, width));
            int startY = Math.Max(0, Math.Min(regionY, height));
            int endX = Math.Max(startX, Math.Min(regionX + regionWidth, width));
            int endY = Math.Max(startY, Math.Min(regionY + regionHeight, height));
            var distinct = new System.Collections.Generic.HashSet<int>();
            long sumLuma = 0;
            long count = 0;
            int minLuma = 255;
            int maxLuma = 0;
            for (int y = startY; y < endY; y += step)
            {
                int row = y * stride;
                for (int x = startX; x < endX; x += step)
                {
                    int index = row + x * 4;
                    int b = pixels[index];
                    int g = pixels[index + 1];
                    int r = pixels[index + 2];
                    distinct.Add((r << 16) | (g << 8) | b);
                    int luma = (r * 299 + g * 587 + b * 114) / 1000;
                    if (luma < minLuma) minLuma = luma;
                    if (luma > maxLuma) maxLuma = luma;
                    sumLuma += luma;
                    count++;
                }
            }
            stats.DistinctColors = distinct.Count;
            stats.MinLuma = count == 0 ? 0 : minLuma;
            stats.MaxLuma = maxLuma;
            stats.MeanLuma = count == 0 ? 0.0 : (double)sumLuma / count;
            return stats;
        }
    }
}
