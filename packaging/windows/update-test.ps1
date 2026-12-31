$ErrorActionPreference = 'Stop'
$t = 'C:\t'
$app = "$env:LOCALAPPDATA\Programs\Swell"
$log = "$env:LOCALAPPDATA\Microsoft\Windows\INetCache\swell-player\updates\install.log"
$old = "$t\released-setup.exe"
Invoke-WebRequest https://github.com/oxakromax/swell-player/releases/download/v2.0.0/swell-player-2.0.0-windows-x86_64-setup.exe -OutFile $old
function Install-Released {
    Start-Process $old '/VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER /NORESTART' -Wait
}
Install-Released
# The new installer, over the same programs, with a mark of its own.
Copy-Item $app $t\payload -Recurse
Remove-Item $t\payload\unins*
'2.0.1' > $t\payload\mark.txt
$iscc = Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup*\ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $iscc) {
    choco install innosetup --version 6.7.1 --no-progress -y | Out-Null
    $iscc = Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup*\ISCC.exe" | Select-Object -First 1
}
& $iscc.FullName /Q /DAppVersion=2.0.1 "/DSourceDir=$t\payload" "/DOutputDir=$t" packaging\windows\swell.iss
if ($LASTEXITCODE) { exit 1 }
New-Item -ItemType Directory $t\www | Out-Null
$server = Start-Process python "-m http.server 8099 --bind 127.0.0.1 --directory $t\www" -PassThru
$env:RUST_LOG = 'info'
$results = @()
function Test-Update($Name, $Exe, $Setup, $Version) {
    Get-Process gdbus, swell-player -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep 1
    Install-Released
    Remove-Item $app\mark.txt, $log -ErrorAction SilentlyContinue
    Copy-Item $Exe $app\bin\swell-player.exe -Force
    $file = "swell-player-$Version-windows-x86_64-setup.exe"
    $dir = "$t\www\dl\v$Version"
    New-Item -ItemType Directory $dir -Force | Out-Null
    Copy-Item $Setup $dir\$file
    "$((Get-FileHash $Setup).Hash.ToLower())  $file" | Set-Content $dir\SHA256SUMS
    $base = "http://127.0.0.1:8099/dl/v$Version"
    @{ tag_name = "v$Version"; assets = @(
            @{ name = 'SHA256SUMS'; size = (Get-Item $dir\SHA256SUMS).Length; browser_download_url = "$base/SHA256SUMS" },
            @{ name = $file; size = (Get-Item $Setup).Length; browser_download_url = "$base/$file" }) } |
        ConvertTo-Json -Depth 5 | Set-Content $t\www\latest
    $swell = Start-Process $app\bin\swell-player.exe -PassThru -RedirectStandardError $t\err.log
    Start-Sleep 40
    $window = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($swell.Id)" | Where-Object CommandLine -Like '*--window*'
    "[$Name] Swell $($swell.Id), gdbus $((Get-Process gdbus -ErrorAction SilentlyContinue).Id)"
    (Get-Process -Id $window.ProcessId).CloseMainWindow()
    $swell.WaitForExit(15000)
    for ($i = 0; $i -lt 90 -and -not ((Test-Path $log) -and (Get-Content $log -Raw) -match 'Log closed'); $i++) {
        if ($i -eq 5) {
            Get-NetTCPConnection -State Established -LocalAddress 127.0.0.1 -ErrorAction SilentlyContinue |
                Format-Table LocalPort, RemotePort, OwningProcess | Out-String
            Get-Process | Where-Object Name -Match 'gdbus|swell' | Format-Table Id, Name | Out-String
        }
        Start-Sleep 1
    }
    Get-Content $t\err.log
    Get-Content $log -ErrorAction SilentlyContinue | Select-String 'Waiting|exited|Ending|Left running|still runs|succeeded|closed|command line'
    $mark = Test-Path $app\mark.txt
    $kept = (Get-FileHash $Exe).Hash -eq (Get-FileHash $app\bin\swell-player.exe).Hash
    $script:results += "RESULT [$Name] installed=$(-not $kept) new-mark=$mark"
}
Test-Update 'old Swell, released 2.0.0 installer' $t\old.exe $old '2.0.0'
Test-Update 'old Swell, new installer' $t\old.exe $t\swell-player-2.0.1-windows-x86_64-setup.exe '2.0.1'
Test-Update 'new Swell, new installer' $t\new.exe $t\swell-player-2.0.1-windows-x86_64-setup.exe '2.0.1'
Test-Update 'new Swell, released 2.0.0 installer' $t\new.exe $old '2.0.0'
$results
Stop-Process $server.Id
