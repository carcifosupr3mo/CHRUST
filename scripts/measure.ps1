param(
    [string]$Exe = "$PSScriptRoot\..\target\release\Chrust.exe",
    [int]$IdleSeconds = 20
)

$Exe = (Resolve-Path $Exe).Path
$size = (Get-Item $Exe).Length / 1MB
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -ArgumentList "--portable" -PassThru
try {
    while ($sw.ElapsedMilliseconds -lt 15000) {
        $p.Refresh()
        if ($p.MainWindowHandle -ne 0) { break }
        Start-Sleep -Milliseconds 20
    }
    $startup = $sw.ElapsedMilliseconds
    Start-Sleep -Seconds 5
    $p.Refresh()
    $cpu0 = $p.TotalProcessorTime.TotalMilliseconds
    $t0 = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $IdleSeconds
    $p.Refresh()
    $cpu1 = $p.TotalProcessorTime.TotalMilliseconds
    $idle = ($cpu1 - $cpu0) / $t0.ElapsedMilliseconds / [Environment]::ProcessorCount * 100
    $q = Get-Process -Id $p.Id
    $ram = $q.PrivateMemorySize64 / 1MB
    $ws = $q.WorkingSet64 / 1MB
    "exe_mb={0:N1} startup_ms={1} shell_private_mb={2:N1} shell_working_set_mb={3:N1} idle_cpu_pct={4:N2}" -f $size, $startup, $ram, $ws, $idle
}
finally {
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
}
