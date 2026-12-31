# Opens Swell for a while, takes a picture of the screen and checks that it is
# still running: what `--help` cannot tell (the graphics, the fonts). Then
# starts it a second time, which only brings the window forward, and closes the
# window. Nobody is signed in, so that ends Swell.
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
# The window is a process that Swell starts.
function Get-Window {
    $child = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($swell.Id)" |
        Where-Object CommandLine -Like '*--window*' | Select-Object -First 1
    if ($child) { Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue }
}
$window = Get-Window
$title = if ($window) { $window.MainWindowTitle }

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
$bitmap.Save((Join-Path $PWD $Picture))

function Stop-Swell($Wrong) {
    foreach ($process in $swell, $window) {
        if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    }
    Get-Content $log -ErrorAction SilentlyContinue
    if ($Wrong) { throw $Wrong }
}
if ($swell.HasExited) { Stop-Swell "Swell ended by itself (exit code $($swell.ExitCode))" }
if ($title -ne 'Swell') { Stop-Swell "Swell has no window (title: '$title')" }
foreach ($process in $swell, $window) {
    $process.Refresh()
    Write-Output "$($process.Id): $([int]($process.PrivateMemorySize64 / 1MB)) MB"
}

$second = Start-Process -FilePath (Resolve-Path $Program) -PassThru
if (-not $second.WaitForExit(15000)) {
    Stop-Process -Id $second.Id -Force
    Stop-Swell 'a second Swell stayed open'
}
if ((Get-Window).Id -ne $window.Id) { Stop-Swell 'a second Swell opened another window' }

if (-not $window.CloseMainWindow()) { Stop-Swell 'the window cannot be closed' }
if (-not $window.WaitForExit(10000)) { Stop-Swell 'the window did not end' }
if (-not $swell.WaitForExit(10000)) { Stop-Swell 'Swell did not end with its window' }
Stop-Swell
Write-Output "Swell's window opened and closed"
