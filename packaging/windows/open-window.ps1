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

$ended = $swell.HasExited
if (-not $ended) { Stop-Process -Id $swell.Id -Force }
Get-Content $log -ErrorAction SilentlyContinue
if ($ended) { throw "Swell ended by itself (exit code $($swell.ExitCode))" }
if ($title -ne 'Swell') { throw "Swell has no window (title: '$title')" }
Write-Output "Swell's window is open"
