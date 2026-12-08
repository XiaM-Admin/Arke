# Clicks a control of the running Arke window by its accessible name (UI Automation), so the
# interaction is the one a screen-reader user would perform, not a guessed pixel.
#
#   powershell -NoProfile -File uia-click.ps1 -Title <window title part> -Name <accessible name> [-Dump]
param(
  [string] $Title = "",
  [string] $Process = "arke-0.27.0",
  [string] $Name = "",
  [switch] $Dump
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowTextW(IntPtr h, [Out] char[] s, int n);
  static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string TitleOf(IntPtr h) { var buf = new char[512]; int n = GetWindowTextW(h, buf, 512); return new string(buf, 0, n); }
  // The biggest visible window of process `pid` (GPUI windows carry no title of their own).
  public static IntPtr FindByPid(uint pid) {
    IntPtr best = IntPtr.Zero; long area = 0;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid || !IsWindowVisible(h) || Class(h) == "ConsoleWindowClass") return true;
      R r; GetWindowRect(h, out r); long a = (long)(r.r - r.l) * (r.b - r.t);
      if (a > area) { area = a; best = h; }
      return true;
    }, IntPtr.Zero);
    return best;
  }
  public static IntPtr Find(string title) {
    IntPtr best = IntPtr.Zero; long area = 0;
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h) || Class(h) == "ConsoleWindowClass") return true;
      if (TitleOf(h).IndexOf(title, StringComparison.OrdinalIgnoreCase) < 0) return true;
      R r; GetWindowRect(h, out r); long a = (long)(r.r - r.l) * (r.b - r.t);
      if (a > area) { area = a; best = h; }
      return true;
    }, IntPtr.Zero);
    return best;
  }
}
'@

$hwnd = [IntPtr]::Zero
if ($Title -ne "") {
  $hwnd = [W]::Find($Title)
} else {
  # `Get-Process -Name` does not match a name with dots reliably; filter instead.
  $proc = Get-Process -ErrorAction SilentlyContinue |
    Where-Object { $_.ProcessName -eq $Process } |
    Sort-Object StartTime | Select-Object -Last 1
  if ($proc) { $hwnd = [W]::FindByPid([uint32]$proc.Id) }
}
if ($hwnd -eq [IntPtr]::Zero) { Write-Host "no window (title '$Title', process $Process)"; exit 2 }
[W]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 400
$root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)

function Walk($el, $depth) {
  if ($depth -gt 14) { return }
  $child = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetFirstChild($el)
  while ($null -ne $child) {
    $c = $child.Current
    if ($c.Name) { Write-Host ("{0}{1} [{2}] {3}" -f (" " * $depth), $c.ControlType.ProgrammaticName, $c.AutomationId, $c.Name) }
    Walk $child ($depth + 1)
    $child = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetNextSibling($child)
  }
}

if ($Dump) { Walk $root 0; exit 0 }
if ($Name -eq "") { Write-Host "pass -Name"; exit 2 }

$cond = New-Object System.Windows.Automation.PropertyCondition(
  [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
$target = $root.FindFirst([System.Windows.Automation.TreeViewScope]::Descendants, $cond)
if ($null -eq $target) {
  # Popup windows (the video menu is one) are separate top-level windows of the same process.
  $all = [System.Windows.Automation.AutomationElement]::RootElement.FindAll(
    [System.Windows.Automation.TreeViewScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($w in $all) {
    $t = $w.FindFirst([System.Windows.Automation.TreeViewScope]::Descendants, $cond)
    if ($null -ne $t) { $target = $t; break }
  }
}
if ($null -eq $target) { Write-Host "no control named '$Name'"; exit 3 }
$invoke = $null
if ($target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
  $invoke.Invoke()
  Write-Host "invoked '$Name'"
} else {
  $target.SetFocus()
  $r = $target.Current.BoundingRectangle
  Add-Type -AssemblyName System.Windows.Forms
  [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point(
    [int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
  Start-Sleep -Milliseconds 200
  Add-Type @'
using System; using System.Runtime.InteropServices;
public static class M {
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
  public static void Click() { mouse_event(0x0002, 0, 0, 0, IntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(0x0004, 0, 0, 0, IntPtr.Zero); }
}
'@
  [M]::Click()
  Write-Host "clicked '$Name' at $($r.X),$($r.Y)"
}
