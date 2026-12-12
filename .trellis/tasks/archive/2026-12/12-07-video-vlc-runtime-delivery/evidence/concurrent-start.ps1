# Two Arke processes starting at the same moment on one profile: exactly one prepares the video
# runtime, the other waits and then verifies the same identity. Both must play.
#
#   powershell -NoProfile -File concurrent-start.ps1 -Exe <arke.exe> -Folder <dir> -Out <dir>
param(
  [Parameter(Mandatory = $true)] [string] $Exe,
  [Parameter(Mandatory = $true)] [string] $Folder,
  [Parameter(Mandatory = $true)] [string] $Out
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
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
}
'@
New-Item -ItemType Directory -Force $Out | Out-Null
$profileDir = Join-Path $Out "profile"
Remove-Item -Recurse -Force $profileDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$profileDir\Roaming\Arke", "$profileDir\Local" | Out-Null
$settings = @{ whats_new_auto=$false; keep_running=$false; update_auto=$false; open_folders_in_arke=$false
  welcome_seen=$true; theme="dark"; window=@{x=40;y=40;width=1200;height=800;maximized=$false} }
[IO.File]::WriteAllText("$profileDir\Roaming\Arke\settings.json", ($settings | ConvertTo-Json -Depth 4))
$root = Join-Path $profileDir "Local\Arke\runtimes\vlc\3.0.24\x64"
$env:APPDATA="$profileDir\Roaming"; $env:LOCALAPPDATA="$profileDir\Local"
$env:ARKE_NO_FOLDER_HANDLER="1"

$logs = @()
$procs = @()
foreach ($i in 1..2) {
  $env:ARKE_LOG_STDERR = "1"
  $env:ARKE_VIDEO_HOST_LOG = (Join-Path $Out "video-host-$i.log")
  $log = Join-Path $Out "arke-$i.err.log"
  $logs += $log
  $procs += Start-Process -FilePath $Exe -ArgumentList @("--ppid-relaunched","--no-resident",$Folder) `
    -PassThru -RedirectStandardError $log -RedirectStandardOutput (Join-Path $Out "arke-$i.log")
}
# Both are told to play at once: the first to reach the prepare path unpacks, the second finds the
# lock, waits, then verifies the published tree.
Start-Sleep -Milliseconds 1200
foreach ($p in $procs) {
  $w = [W]::WindowOf([uint32]$p.Id)
  if ($w -eq [IntPtr]::Zero) { continue }
  [W]::SetForegroundWindow($w) | Out-Null
  Start-Sleep -Milliseconds 120
  [System.Windows.Forms.SendKeys]::SendWait("d")
  Start-Sleep -Milliseconds 80
  [System.Windows.Forms.SendKeys]::SendWait(" ")
  Start-Sleep -Milliseconds 60
}
Start-Sleep -Milliseconds 100
$started = Get-Date
$deadline = (Get-Date).AddSeconds(90)
$identities = @{}
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 200
  foreach ($log in $logs) {
    if (-not (Test-Path $log)) { continue }
    foreach ($line in (Select-String -Path $log -Pattern 'video runtime (prepared|reusable)')) {
      $identities[$line.Line] = $true
    }
  }
  if ($identities.Count -ge 2) { break }
}
foreach ($line in ($identities.Keys | Sort-Object)) { Write-Host $line }
$dirs = @(Get-ChildItem -Path $root -Directory -ErrorAction SilentlyContinue)
Write-Host ("identities on disk: {0}" -f $dirs.Count)
foreach ($p in $procs) {
  if (-not $p.HasExited) { $p.CloseMainWindow() | Out-Null }
  if (-not $p.WaitForExit(4000)) { $p.Kill() }
}
$played = 0
foreach ($i in 1..2) {
  $h = Join-Path $Out "video-host-$i.log"
  if ((Test-Path $h) -and (Select-String -Path $h -Pattern 'video displayed frame 1' -Quiet)) { $played++ }
}
Write-Host ("both played a picture: {0}/2" -f $played)
