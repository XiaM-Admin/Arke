# Drives a built Arke in an isolated profile: opens a folder, presses keys, screenshots the
# Quick Look window and (optionally) records PresentMon's present trace for arke.exe.
#
#   powershell -NoProfile -File drive-arke.ps1 -Exe <arke.exe> -Folder <dir> -Keys "down space" \
#       -Out <dir> -PresentSeconds 30
param(
  [Parameter(Mandatory = $true)] [string] $Exe,
  [Parameter(Mandatory = $true)] [string] $Folder,
  [string] $Keys = "down space",
  [Parameter(Mandatory = $true)] [string] $Out,
  [int] $PresentSeconds = 0,
  [int] $Shots = 1,
  [int] $ShotDelayMs = 4000,
  [string] $LeftClick = "",     # "x,y" in screen pixels, after $Keys
  [string] $Clicks = "",        # "ms@x,y;ms@x,y;…" left clicks after the first shot
  [string] $UiaClicks = "",     # "name|name|…": click controls by accessible name (UI Automation)
  [int] $HoldSeconds = 0,       # keep the window open this long after the last step
  [int] $SelectDowns = 1,       # Down presses before Space (the folder is sorted by name)
  [string] $ExtraKeys = "",     # sent after $ShotDelayMs of the first shot
  [string] $MoveTo = "",        # "x,y,w,h" in screen pixels, before $Keys
  [switch] $KeepProfile,        # reuse the profile (and its prepared runtime) from an earlier run
  [string] $ProfileDir = "",    # share one profile between runs (a concurrency check)
  [string] $RuntimeDir = "",    # ARKE_VLC_RUNTIME_DIR: load a runtime the user supplied
  [switch] $Fullscreen
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int s);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool p);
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
  public static void Click(int x, int y, bool right) {
    SetCursorPos(x, y);
    System.Threading.Thread.Sleep(120);
    uint down = right ? 0x0008u : 0x0002u, up = right ? 0x0010u : 0x0004u;
    mouse_event(down, 0, 0, 0, IntPtr.Zero);
    System.Threading.Thread.Sleep(60);
    mouse_event(up, 0, 0, 0, IntPtr.Zero);
  }
}
'@
[W]::SetProcessDPIAware() | Out-Null

# A profile of its own: nothing of the real one is read or written.
$profileDir = if ($ProfileDir -ne "") { $ProfileDir } else { Join-Path $Out "profile" }
if (-not $KeepProfile -and $ProfileDir -eq "") {
  Remove-Item -Recurse -Force $profileDir -ErrorAction SilentlyContinue
}
New-Item -ItemType Directory -Force "$profileDir\Roaming\Arke", "$profileDir\Local" | Out-Null
$settings = @{ whats_new_auto = $false; keep_running = $false; update_auto = $false
  open_folders_in_arke = $false; welcome_seen = $true; theme = "dark"
  window = @{ x = 40; y = 40; width = 1500; height = 900; maximized = $false } }
[IO.File]::WriteAllText("$profileDir\Roaming\Arke\settings.json", ($settings | ConvertTo-Json -Depth 4))

$needle = (Split-Path -Leaf $Folder)
$procName = (Split-Path -Leaf $Exe)
$env:APPDATA = "$profileDir\Roaming"
$env:LOCALAPPDATA = "$profileDir\Local"
$env:ARKE_NO_FOLDER_HANDLER = "1"
$env:RUST_LOG = "info"
if ($RuntimeDir -ne "") { $env:ARKE_VLC_RUNTIME_DIR = $RuntimeDir } else { Remove-Item Env:ARKE_VLC_RUNTIME_DIR -ErrorAction SilentlyContinue }
# A release build otherwise logs to a file inside the profile; the acceptance runs keep stderr.
$env:ARKE_LOG_STDERR = "1"
$env:ARKE_VIDEO_HOST_LOG = (Join-Path $Out "video-host.log")
Get-CimInstance Win32_Process -Filter "Name='$procName'" |
  Where-Object { $_.CommandLine -like "*$needle*" } |
  ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
Start-Sleep -Milliseconds 500
$log = Join-Path $Out "arke.log"
$err = Join-Path $Out "arke.err.log"
$proc = Start-Process -FilePath $Exe -ArgumentList @("--ppid-relaunched", "--no-resident", $Folder) `
  -PassThru -RedirectStandardOutput $log -RedirectStandardError $err
Write-Host "arke pid $($proc.Id)"

# Arke starts itself again under its disguise parent, so the window belongs to a copy whose
# command line still names our folder: find that process, not the one Start-Process returned.
$needle = (Split-Path -Leaf $Folder)
$procName = (Split-Path -Leaf $Exe)
$pids = @()
for ($i = 0; $i -lt 300 -and $pids.Count -eq 0; $i++) {
  Start-Sleep -Milliseconds 100
  $pids = @(Get-CimInstance Win32_Process -Filter "Name='$procName'" |
    Where-Object { $_.CommandLine -like "*$needle*" } | Select-Object -ExpandProperty ProcessId)
}
$window = [IntPtr]::Zero
$arkePid = 0
for ($i = 0; $i -lt 300 -and $window -eq [IntPtr]::Zero; $i++) {
  Start-Sleep -Milliseconds 100
  foreach ($candidate in $pids) {
    $window = [W]::WindowOf([uint32]$candidate)
    if ($window -ne [IntPtr]::Zero) { $arkePid = $candidate; break }
  }
  if ($window -eq [IntPtr]::Zero) {
    $pids = @(Get-CimInstance Win32_Process -Filter "Name='$procName'" |
      Where-Object { $_.CommandLine -like "*$needle*" } | Select-Object -ExpandProperty ProcessId)
  }
}
$proc = Get-Process -Id $arkePid
Write-Host "arke window pid $arkePid"
if ($window -eq [IntPtr]::Zero) { throw "no window" }
Start-Sleep -Milliseconds 800
[W]::ShowWindow($window, 9) | Out-Null   # SW_RESTORE
if ($MoveTo -ne "") {
  $g = $MoveTo -split ','
  [W]::MoveWindow($window, [int]$g[0], [int]$g[1], [int]$g[2], [int]$g[3], $true) | Out-Null
  Start-Sleep -Milliseconds 700
}
[W]::SetForegroundWindow($window) | Out-Null
Start-Sleep -Milliseconds 500

# PresentMon over the whole interaction: what the app actually presented, with when.
$pm = $null
if ($PresentSeconds -gt 0) {
  $csv = Join-Path $Out "presentmon.csv"
  Remove-Item -Force $csv -ErrorAction SilentlyContinue
  $pmLog = Join-Path $Out "presentmon.log"
  $pmArgs = @("-process_id", "$arkePid", "-output_file", $csv, "-stop_existing_session",
    "-no_console_stats", "-timed", "$PresentSeconds", "-terminate_after_timed")
  # Detached and quiet: PresentMon must not keep this script waiting on its own console.
  Start-Process -FilePath "presentmon" -ArgumentList $pmArgs -WindowStyle Hidden `
    -RedirectStandardOutput $pmLog -RedirectStandardError "$pmLog.err" | Out-Null
  Start-Sleep -Milliseconds 1200
}

# SendKeys: a one-character key (a letter, or the space) goes as it is; a named key in braces
# ({SPACE} is not one of SendKeys' names, " " is).
function Send-Key([string]$key) {
  if ($key -eq "space") { [System.Windows.Forms.SendKeys]::SendWait(" ") ; return }
  if ($key.Length -eq 1) { [System.Windows.Forms.SendKeys]::SendWait($key); return }
  [System.Windows.Forms.SendKeys]::SendWait("{" + $key.ToUpperInvariant() + "}")
}

$sequence = @()
for ($i = 0; $i -lt $SelectDowns; $i++) { $sequence += "down" }
if ($Keys -ne "") { $sequence += ($Keys -split ' ') }
foreach ($key in $sequence) {
  if ($key -eq "") { continue }
  Send-Key $key
  Start-Sleep -Milliseconds 350
}
if ($LeftClick -ne "") {
  $xy = $LeftClick -split ','
  [W]::Click([int]$xy[0], [int]$xy[1], $false)
  Start-Sleep -Milliseconds 400
}

function Shot([string]$name) {
  # Park the pointer outside the window so the fading video controls are gone: what is left is the
  # picture and whatever the engine composited into it (subtitles).
  [W]::SetCursorPos(2, 800) | Out-Null
  Start-Sleep -Milliseconds 2200
  $r = [W]::Frame($window)
  $w = $r.r - $r.l; $h = $r.b - $r.t
  if ($w -le 0 -or $h -le 0) { return }
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.l, $r.t, 0, 0, $bmp.Size)
  $g.Dispose()
  $file = Join-Path $Out "$name.png"
  $bmp.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
  # Pixel at the middle of the picture: the video is there, not the background.
  $mid = $bmp.GetPixel([int]($w / 2), [int]($h / 2))
  $bmp.Dispose()
  Write-Host "shot $file ${w}x${h} mid=#$('{0:X2}{1:X2}{2:X2}' -f $mid.R, $mid.G, $mid.B)"
}

$n = 0
while ($n -lt $Shots) {
  Start-Sleep -Milliseconds $ShotDelayMs
  Shot ("shot{0}" -f $n)
  $n++
  if ($ExtraKeys -ne "") {
    foreach ($key in ($ExtraKeys -split ' ')) {
      Send-Key $key
      Start-Sleep -Milliseconds 400
    }
    $ExtraKeys = ""
  }
}
if ($Clicks -ne "") {
  Shot "before-clicks"
  foreach ($step in ($Clicks -split ';')) {
    if ($step -eq "") { continue }
    $parts = $step -split '@'
    $delay = [int]$parts[0]
    $xy = $parts[1] -split ','
    # The bar fades when the pointer is away; a move onto the card brings it back before the click.
    [W]::SetCursorPos([int]$xy[0], [int]$xy[1]) | Out-Null
    Start-Sleep -Milliseconds 900
    [W]::Click([int]$xy[0], [int]$xy[1], $false)
    Start-Sleep -Milliseconds 500
    Shot ("after-" + ($step -replace '[@,]', '_'))
  }
}
if ($UiaClicks -ne "") {
  $uia = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) "uia-click.ps1"
  $title = (Split-Path -Leaf $Folder)
  $i = 0
  foreach ($name in ($UiaClicks -split '\|')) {
    if ($name -eq "") { continue }
    Start-Sleep -Milliseconds 700
    & powershell -NoProfile -ExecutionPolicy Bypass -File $uia -Title $title -Name $name
    Start-Sleep -Milliseconds 900
    $i++
    Shot ("uia{0}" -f $i)
  }
}
if ($HoldSeconds -gt 0) { Start-Sleep -Seconds $HoldSeconds }
if ($PresentSeconds -gt 0) {
  $deadline = (Get-Date).AddSeconds($PresentSeconds + 25)
  while ((Get-Date) -lt $deadline -and (Get-Process presentmon -ErrorAction SilentlyContinue)) {
    Start-Sleep -Milliseconds 500
  }
  Get-Process presentmon -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 800
}
# Leave without the tray, like a user with Space.
Send-Key "esc"
Start-Sleep -Milliseconds 300
if (-not $proc.HasExited) { $proc.CloseMainWindow() | Out-Null }
if (-not $proc.WaitForExit(4000)) { $proc.Kill() }
Write-Host "done"
