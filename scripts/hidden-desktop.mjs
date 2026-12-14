// Starting a Windows program whose windows are not seen and can never
// become the active window of the desktop the user works on.
//
// A program started minimised still activates its window when it comes
// up, and takes the keyboard from whatever the user is typing into
// (measured: the foreground window changed at every start, also with
// "minimised, not activated"). The windows are therefore put on a desktop
// of their own (a Windows desktop object, not a virtual desktop). Nothing
// on it can become the active window of another desktop, whatever the
// program does with its windows.
//
// What a check needs from the window is done without a click: the page is
// driven over the debugging port (see cdp.mjs); the title is read and the
// window is asked to close from a thread that is put on that desktop
// (windows are listed, and sent messages, only from their own desktop;
// `Get-Process` sees no MainWindowTitle for them).
//
// Windows only. No dependency: PowerShell compiles the few calls.
import { execFileSync } from "node:child_process";

const NATIVE = `
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Threading;
using System.Runtime.InteropServices;
public static class HiddenDesktop {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string reserved, desktop, title;
    public int x, y, xSize, ySize, xChars, yChars, fill, flags;
    public short show, reserved2; public IntPtr reserved3, stdIn, stdOut, stdErr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr process, thread; public int pid, tid; }
  public delegate bool EnumProc(IntPtr hwnd, IntPtr l);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern bool CreateProcessW(string app, IntPtr cmd, IntPtr pa, IntPtr ta, bool inherit, int flags, IntPtr env, string dir, ref SI si, out PI pi);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
  [DllImport("kernel32.dll", SetLastError = true)]
  static extern bool DuplicateHandle(IntPtr fromProcess, IntPtr handle, IntPtr toProcess, out IntPtr copy, uint access, bool inherit, uint options);
  [DllImport("kernel32.dll")] static extern int ResumeThread(IntPtr thread);
  [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr process, uint code);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr devmode, int flags, uint access, IntPtr sa);
  [DllImport("user32.dll", SetLastError = true)] static extern bool SetThreadDesktop(IntPtr desktop);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, int cmd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, int msg, IntPtr w, IntPtr l);

  static IntPtr Desktop(string name) {
    IntPtr d = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
    if (d == IntPtr.Zero) throw new Exception("CreateDesktop failed: " + Marshal.GetLastWin32Error());
    return d;
  }

  // Starts a program, its window shown the given way (nCmdShow), on the
  // named desktop (empty: the user's). Never falls back to the user's.
  // cmd: the whole command line (empty: none). CreateProcessW may write to
  // it, so it is passed in a buffer of its own.
  public static int Run(string app, string cmd, short show, string desktop) {
    SI si = new SI(); si.cb = Marshal.SizeOf(typeof(SI));
    // 0x100 (STARTF_USESTDHANDLES) with empty handles: the program gets no
    // standard streams. A console program (a Tauri debug build, for one)
    // would otherwise keep this PowerShell's output pipe open, and the
    // caller's execFileSync would wait until the program ends.
    si.flags = 1 | 0x100; si.show = show;
    IntPtr d = IntPtr.Zero;
    if (desktop != "") { d = Desktop(desktop); si.desktop = desktop; }
    PI pi;
    // 0x4 (CREATE_SUSPENDED): the program waits until it holds the desktop.
    IntPtr line = cmd == "" ? IntPtr.Zero : Marshal.StringToHGlobalUni(cmd);
    bool ok = CreateProcessW(app, line, IntPtr.Zero, IntPtr.Zero, false, 0x4, IntPtr.Zero, null, ref si, out pi);
    if (line != IntPtr.Zero) Marshal.FreeHGlobal(line);
    if (!ok)
      throw new Exception("CreateProcess failed: " + Marshal.GetLastWin32Error());
    // A desktop is destroyed when its last handle is closed, and this
    // PowerShell's handle closes when it exits, right after this returns.
    // A program that has not yet made its first window by then (one that
    // reads files before it does) finds no desktop and dies, or fails to
    // make its window. A copy of the handle in the program keeps the desktop
    // as long as the program runs. 0x2: DUPLICATE_SAME_ACCESS.
    if (d != IntPtr.Zero) {
      IntPtr copy;
      if (!DuplicateHandle(GetCurrentProcess(), d, pi.process, out copy, 0, false, 0x2)) {
        int error = Marshal.GetLastWin32Error();
        TerminateProcess(pi.process, 1); CloseHandle(pi.process); CloseHandle(pi.thread);
        throw new Exception("DuplicateHandle failed: " + error);
      }
    }
    ResumeThread(pi.thread);
    CloseHandle(pi.process); CloseHandle(pi.thread);
    return pi.pid;
  }

  // The main window of a process: looked for from a thread that is put
  // on the window's desktop (windows are listed, and sent messages, only
  // from their own desktop).
  static IntPtr Find(int pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows(delegate(IntPtr h, IntPtr l) {
      int owner; GetWindowThreadProcessId(h, out owner);
      if (owner == pid && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) {
        StringBuilder s = new StringBuilder(256);
        if (GetWindowTextW(h, s, 256) > 0) { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  static string On(string desktop, Func<string> f) {
    string result = ""; Exception error = null;
    Thread t = new Thread(delegate() {
      try {
        if (desktop != "" && !SetThreadDesktop(Desktop(desktop))) throw new Exception("SetThreadDesktop failed: " + Marshal.GetLastWin32Error());
        result = f();
      } catch (Exception e) { error = e; }
    });
    t.Start(); t.Join();
    if (error != null) throw error;
    return result;
  }
  // The title as character codes: the console's code page would garble the text.
  public static string Title(int pid, string desktop) {
    return On(desktop, delegate() {
      IntPtr h = Find(pid); if (h == IntPtr.Zero) return "";
      StringBuilder s = new StringBuilder(256); GetWindowTextW(h, s, 256);
      string[] codes = new string[s.Length];
      for (int i = 0; i < s.Length; i++) codes[i] = ((int)s[i]).ToString();
      return String.Join(",", codes);
    });
  }
  // Asks the window to close, as the X button does (WM_CLOSE).
  public static string Close(int pid, string desktop) {
    return On(desktop, delegate() {
      IntPtr h = Find(pid);
      return h != IntPtr.Zero && PostMessageW(h, 0x0010, IntPtr.Zero, IntPtr.Zero) ? "True" : "False";
    });
  }
}
"@
`;

function powershell(script) {
  return execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).trim();
}
const quoted = (text) => `'${String(text).replaceAll("'", "''")}'`;

/** The desktop the windows are put on when none is named. */
export const HIDDEN = "hidden-check";
/** nCmdShow: minimised and not activated; a normal window that is not activated. */
export const SW_SHOWMINNOACTIVE = 7;
export const SW_SHOWNOACTIVATE = 4;

/**
 * Starts a program and gives its process id. `env` is added to this
 * process's environment. `desktop` is the desktop its windows live on;
 * an empty name is the user's own (the window is then shown the way
 * `show` says, which keeps it from being activated at the start, not
 * from activating itself later). Never falls back to the user's desktop:
 * if the other one cannot be made, this throws.
 */
/** args: arguments for the program, each quoted as Windows programs expect (no embedded quotes). */
export function startHidden(exe, { env = {}, desktop = HIDDEN, show = SW_SHOWMINNOACTIVE, args = [] } = {}) {
  const set = Object.entries(env)
    .map(([k, v]) => `$env:${k}=${quoted(v)}`)
    .join("; ");
  return Number(powershell(`${set}; ${NATIVE}; [HiddenDesktop]::Run(${quoted(exe)}, ${quoted(args.length ? [exe, ...args].map((a) => `"${a}"`).join(" ") : "")}, ${show}, ${quoted(desktop)})`));
}

/** The title of the process's main window, "" when it has none (yet). */
export function windowTitle(pid, desktop = HIDDEN) {
  try {
    // As character codes: the console's code page would garble the text.
    const codes = powershell(`${NATIVE}; [HiddenDesktop]::Title(${Number(pid)}, ${quoted(desktop)})`);
    return codes ? String.fromCharCode(...codes.split(",").map(Number)) : "";
  } catch {
    return "";
  }
}

/** Asks the window to close, as the X button does. True if it was asked. */
export function closeWindow(pid, desktop = HIDDEN) {
  return powershell(`${NATIVE}; [HiddenDesktop]::Close(${Number(pid)}, ${quoted(desktop)})`) === "True";
}
