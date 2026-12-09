# Write the measurement builds of out/bench/ to the board one after another and keep each one's log.
#
#   powershell -ExecutionPolicy Bypass -File tools\bench_series.ps1
#
# The board must be in the boot loader to begin with (the RP2350 drive): BOOT + RESET, or the key
# chord (bottom-right + top-right held, then top-left). Every build made with the `bench` feature
# returns to the boot loader by itself after 60 s, so the series then runs with nobody at the board.
# At the end the ordinary firmware named by -Final is written.
#
# Logs: out\bench\logs\<name>.log (everything) ; the lines that matter are also printed.
#
# Each build is written and read by a child process of its own (-One). Reason, 2026-12-06: when the
# board leaves, the serial port object of .NET keeps a dead handle until its process ends, the port
# stays in the list, and the next build's port was then not seen as new - four logs were lost.
param(
    [string]$Out = '\\wsl.localhost\Ubuntu\home\ogu\workspace\agar-mini\rmk-keyboard-agar-mini\out',
    [string]$Final = 'agar-mini-usb-log+display-ui.uf2',
    [string]$Only = '*',
    [int]$Skip = 0,
    [int]$WaitMinutes = 120,
    [string]$One = '',
    [string]$Log = ''
)

function Wait-BootDrive([int]$Seconds) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $v = Get-Volume | Where-Object { $_.FileSystemLabel -eq 'RP2350' }
        if ($v) { return "$($v.DriveLetter):\" }
        Start-Sleep -Milliseconds 700
    }
    return $null
}

if ($One) {
    # ---- child: one build ----
    $drive = Wait-BootDrive 10
    if (-not $drive) { '   no RP2350 drive'; exit 1 }
    $before = [System.IO.Ports.SerialPort]::GetPortNames()
    Copy-Item $One $drive -ErrorAction SilentlyContinue
    $port = $null
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        $new = [System.IO.Ports.SerialPort]::GetPortNames() | Where-Object { $before -notcontains $_ }
        if ($new) { $port = @($new)[0]; break }
    }
    if (-not $port) { '   no serial port appeared (the build did not start, or stopped before USB)'; exit 2 }
    Start-Sleep -Milliseconds 700
    $p = New-Object System.IO.Ports.SerialPort $port
    $p.DtrEnable = $true
    $sb = New-Object System.Text.StringBuilder
    $stayed = $false
    try {
        $p.Open()
        $end = (Get-Date).AddSeconds(100)
        while ((Get-Date) -lt $end) { $s = $p.ReadExisting(); if ($s) { [void]$sb.Append($s) }; Start-Sleep -Milliseconds 100 }
        $stayed = $true
    } catch { } finally { try { $p.Dispose() } catch { } }
    $text = $sb.ToString()
    if ($Log) { $text | Set-Content -Encoding utf8 $Log }
    ($text -split "`n") | Where-Object { $_ -match 'bench|ui-lab|ui:|PSRAM|stop|WARN|ERROR|settings' } |
        ForEach-Object { '   ' + (($_ -replace '^\[\s*(\d+)ms (INFO|WARN|ERROR) *\] ', '$1 $2 ').TrimEnd()) }
    if ($stayed) { '   still running after 100 s: it did not return to the boot loader' }
    exit 0
}

# ---- parent: the series ----
$bench = Join-Path $Out 'bench'
$logs = Join-Path $bench 'logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$wait = $WaitMinutes * 60
foreach ($uf2 in (Get-ChildItem $bench -Filter "$Only.uf2" | Sort-Object Name | Select-Object -Skip $Skip)) {
    $drive = Wait-BootDrive $wait
    if (-not $drive) { "no RP2350 drive within $wait s, stopping before $($uf2.Name)"; exit 1 }
    $wait = 180
    "=== $($uf2.Name)  $(Get-Date -Format HH:mm:ss)"
    powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -One $uf2.FullName -Log (Join-Path $logs ($uf2.BaseName + '.log'))
}
$drive = Wait-BootDrive 180
if ($drive -and $Final) {
    Copy-Item (Join-Path $Out $Final) $drive
    "=== final: $Final written  $(Get-Date -Format HH:mm:ss)"
} else {
    '=== no boot drive at the end: the ordinary firmware was NOT written'
}
