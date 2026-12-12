# One run of the real Arke window with the video's track menus operated through UI Automation:
# open the folder, play the item, click the subtitles chip, choose Off, open the audio section,
# drawing a screenshot after each step. Isolated profile; the user's own Arke is untouched.
#
#   powershell -NoProfile -File menu-check.ps1 -Exe <arke.exe> -Folder <dir> -Out <dir> [-Drop 1]
param(
  [Parameter(Mandatory = $true)] [string] $Exe,
  [Parameter(Mandatory = $true)] [string] $Folder,
  [Parameter(Mandatory = $true)] [string] $Out,
  [int] $Drop = 1
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
  static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static IntPtr WindowOf(uint pid) {
    IntPtr best = IntPtr.Zero; long area = 0;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h) && Class(h) != "ConsoleWindowClass") {
        R r; GetWindowRect(h, out r); long a = (long)(r.r - r.l) * (r.b - r.t);
        if (a > area) { area = a; best = h; }
      }
      return true;
    }, IntPtr.Zero);
    return best;
  }
  public static R Frame(IntPtr h) { R r; DwmGetWindowAttribute(h, 9, out r, 16); return r; }
  public static void Click(int x, int y) {
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(150);
    mouse_event(0x0002, 0, 0, 0, IntPtr.Zero);
    System.Threading.Thread.Sleep(70);
    mouse_event(0x0004, 0, 0, 0, IntPtr.Zero);
  }
}
'@
[W]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null

$profileDir = Join-Path $Out "profile"
Remove-Item -Recurse -Force $profileDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$profileDir\Roaming\Arke", "$profileDir\Local" | Out-Null
$settings = @{ whats_new_auto=$false; keep_running=$false; update_auto=$false; open_folders_in_arke=$false
  welcome_seen=$true; theme="dark"; window=@{x=40;y=40;width=1500;height=900;maximized=$false} }
[IO.File]::WriteAllText("$profileDir\Roaming\Arke\settings.json", ($settings | ConvertTo-Json -Depth 4))
$env:APPDATA="$profileDir\Roaming"; $env:LOCALAPPDATA="$profileDir\Local"
$env:ARKE_NO_FOLDER_HANDLER="1"; $env:RUST_LOG="info"; $env:ARKE_LOG_STDERR="1"
$env:ARKE_VIDEO_HOST_LOG=(Join-Path $Out "video-host.log")
$log = Join-Path $Out "arke.err.log"
$p = Start-Process -FilePath $Exe -ArgumentList @("--ppid-relaunched","--no-resident",$Folder) `
  -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $Out "arke.log")

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 300 -and $hwnd -eq [IntPtr]::Zero; $i++) {
  Start-Sleep -Milliseconds 100
  $hwnd = [W]::WindowOf([uint32]$p.Id)
}
if ($hwnd -eq [IntPtr]::Zero) { throw "no window" }
Start-Sleep -Milliseconds 900
[W]::ShowWindow($hwnd, 9) | Out-Null
[W]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 600

for ($i = 0; $i -lt $Drop; $i++) { [System.Windows.Forms.SendKeys]::SendWait("d"); Start-Sleep -Milliseconds 250 }
[System.Windows.Forms.SendKeys]::SendWait(" ")

function Shot([string]$name) {
  $r = [W]::Frame($hwnd)
  $w = $r.r - $r.l; $h = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.l, $r.t, 0, 0, $bmp.Size)
  $g.Dispose()
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
  Write-Host "shot $name"
}

# The engine's first picture: that is when the bar and the chips are there.
$deadline = (Get-Date).AddSeconds(25)
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 150
  if ((Test-Path $env:ARKE_VIDEO_HOST_LOG) -and
      (Select-String -Path $env:ARKE_VIDEO_HOST_LOG -Pattern 'video displayed frame 1' -Quiet)) { break }
}
Start-Sleep -Milliseconds 800

function Find([string]$name) {
  $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $cond = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty, $name)
  $found = $root.FindFirst([System.Windows.Automation.TreeViewScope]::Descendants, $cond)
  if ($null -eq $found) {
    $tops = [System.Windows.Automation.AutomationElement]::RootElement.FindAll(
      [System.Windows.Automation.TreeViewScope]::Children,
      [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($w in $tops) {
      $t = $w.FindFirst([System.Windows.Automation.TreeViewScope]::Descendants, $cond)
      if ($null -ne $t) { return $t }
    }
  }
  return $found
}

function Names() {
  $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $all = $root.FindAll([System.Windows.Automation.TreeViewScope]::Descendants,
    [System.Windows.Automation.Condition]::TrueCondition)
  $out = @()
  foreach ($e in $all) {
    $c = $e.Current
    if ($c.Name) { $out += ("{0}:{1}" -f $c.ControlType.ProgrammaticName.Replace('ControlType.',''), $c.Name) }
  }
  return $out
}

"--- controls with names ---"
(Names | Select-Object -Unique) -join "`n" | Write-Host
Shot "0-playing"

function Press([string]$name, [string]$shot) {
  $el = Find $name
  if ($null -eq $el) { Write-Host "MISSING: $name"; return $false }
  $r = $el.Current.BoundingRectangle
  [W]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
  Start-Sleep -Milliseconds 1200
  Shot $shot
  Write-Host "clicked $name"
  return $true
}

$null = Press "字幕" "1-menu"
$null = Press "关闭" "2-off"
$null = Press "字幕" "3-menu-again"
$null = Press "音轨" "4-after-audio"

$p.CloseMainWindow() | Out-Null
if (-not $p.WaitForExit(4000)) { $p.Kill() }
Write-Host "done"
