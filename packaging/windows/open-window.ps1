# Opens Swell for a while, takes a picture of the screen and checks that it is
# still running: what `--help` cannot tell (the graphics, the fonts).
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Picture,
    [int]$Seconds = 25
)
$ErrorActionPreference = 'Stop'
$log = [IO.Path]::ChangeExtension($Picture, '.log')
$env:RUST_LOG = 'info'
$env:RUST_BACKTRACE = '1'
$swell = Start-Process -FilePath (Resolve-Path $Program) -PassThru -RedirectStandardError $log
Start-Sleep -Seconds $Seconds
$swell.Refresh()
$title = $swell.MainWindowTitle

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
$bitmap.Save((Join-Path $PWD $Picture))

# TEMPORARY: the picture, in the log
$small = New-Object System.Drawing.Bitmap $bitmap, 900, ([int](900 * $screen.Height / $screen.Width))
$small.Save("$env:TEMP\p.jpg", [System.Drawing.Imaging.ImageFormat]::Jpeg)
Write-Output 'PICTURE'
Write-Output ([Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:TEMP\p.jpg"), 'InsertLineBreaks'))
Write-Output 'END'

# TEMPORARY: the window's own bar
Add-Type @'
using System; using System.Runtime.InteropServices;
public struct R { public int L, T, Rt, B; }
public static class U {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
}
'@
$h = $swell.MainWindowHandle
[U]::SetForegroundWindow($h) | Out-Null
function Rect { $r = New-Object R; [U]::GetWindowRect($h, [ref]$r) | Out-Null; $r }
function To($x, $y) { [U]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 400 }
function Click { [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [U]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 1200 }
function Hit($n, $x, $y) { To ($x-3) $y; To $x $y; $v = [U]::SendMessage($h, 0x84, [IntPtr]::Zero, [IntPtr](($y -shl 16) -bor ($x -band 0xffff))); Write-Output "BAR hit $n = $v" }
function Say($n) { $r = Rect; Write-Output "BAR $n $($r.L),$($r.T) $($r.Rt - $r.L)x$($r.B - $r.T) zoomed=$([U]::IsZoomed($h)) iconic=$([U]::IsIconic($h))" }
Say 'start'
# The frame outside the picture is 8 wide at the right.
$r = Rect; $right = $r.Rt - 8
if ([U]::IsZoomed($h)) { $right = $r.Rt - 8 }
$top = [Math]::Max($r.T, 0)
Hit 'strip (2)' ($r.L + 300) ($top + 18)
Hit 'header (2)' ($r.L + 300) ($top + 55)
Hit 'menu (1)' ($right - 58) ($top + 52)
Hit 'min (8)' ($right - 84) ($top + 16)
Hit 'max (9)' ($right - 52) ($top + 16)
Hit 'close (20)' ($right - 20) ($top + 16)
Hit 'top edge (12)' ($r.L + 300) ($top + 2)
To ($right - 52) ($top + 16); Click; Say 'after max'
$r2 = Rect; $right2 = $r2.Rt - 8; $top2 = [Math]::Max($r2.T, 0)
To ($right2 - 52) ($top2 + 16); Click; Say 'after max again'
$r = Rect; $x = $r.L + 300; $y = [Math]::Max($r.T, 0) + 18
To $x $y; [U]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 200
foreach ($i in 1..8) { [U]::SetCursorPos($x + 5*$i, $y + 4*$i) | Out-Null; Start-Sleep -Milliseconds 60 }
[U]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 500; Say 'after drag +40,+32'
$r = Rect; To ($r.Rt - 8 - 84) ([Math]::Max($r.T, 0) + 16); Click; Say 'after min'
[U]::ShowWindow($h, 9) | Out-Null; Start-Sleep 1; Say 'back'
$r = Rect; $cx = $r.Rt - 8 - 20; $cy = [Math]::Max($r.T, 0) + 16
Hit 'close after restore (20)' $cx $cy
Click
foreach ($i in 1..8) { Start-Sleep 1; $swell.Refresh(); if ($swell.HasExited) { Write-Output "BAR closed by its button after $i s"; exit 0 } }
Say "still open, title='$($swell.MainWindowTitle)'"
Hit 'close again (20)' $cx $cy
Click
foreach ($i in 1..5) { Start-Sleep 1; $swell.Refresh(); if ($swell.HasExited) { Write-Output "BAR closed by a second press after $i s"; exit 0 } }
[U]::SendMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
foreach ($i in 1..8) { Start-Sleep 1; $swell.Refresh(); if ($swell.HasExited) { Write-Output "BAR closed by WM_CLOSE after $i s"; exit 0 } }
Say "nothing closes it, title='$($swell.MainWindowTitle)'"

$ended = $swell.HasExited
if (-not $ended) { Stop-Process -Id $swell.Id -Force }
Get-Content $log -ErrorAction SilentlyContinue
if ($ended) { throw "Swell ended by itself (exit code $($swell.ExitCode))" }
if ($title -ne 'Swell') { throw "Swell has no window (title: '$title')" }
Write-Output "Swell's window is open"
