# CI only: registers three ASIO drivers that cannot start (their DLL is no ASIO driver), so the
# audio-io tests can check that Synkopa lists every registered driver, not just the first.
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This writes to HKLM and is meant for CI runners.' }
foreach ($n in 'A', 'B', 'C') {
    $clsid = "{5A9C0F00-0000-4000-8000-00000000000$n}"
    $class = "HKLM:\SOFTWARE\Classes\CLSID\$clsid\InprocServer32"
    New-Item -Path $class -Force -Value "$env:SystemRoot\System32\version.dll" | Out-Null
    $driver = "HKLM:\SOFTWARE\ASIO\Synkopa Test ASIO $n"
    New-Item -Path $driver -Force | Out-Null
    New-ItemProperty -Path $driver -Name CLSID -Value $clsid -Force | Out-Null
    New-ItemProperty -Path $driver -Name Description -Value "Synkopa Test ASIO $n" -Force | Out-Null
}
"SYNKOPA_TEST_ASIO_DRIVERS=1" >> $env:GITHUB_ENV
