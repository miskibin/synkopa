$ErrorActionPreference = 'Stop'

# Copy only Microsoft's redistributable x64 CRT, not DLLs from System32
# or the MSVC debug runtime. Per-user NSIS installs cannot require elevation.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if ($LASTEXITCODE -ne 0 -or -not $installation) {
    throw 'Visual Studio with the x64 MSVC tools is required to stage the redistributable CRT.'
}
$redist = Join-Path $installation 'VC/Redist/MSVC'
$source = Get-ChildItem -LiteralPath $redist -Directory |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+(?:\.\d+)?$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Get-ChildItem (Join-Path $_.FullName 'x64/Microsoft.VC*.CRT') -Directory -ErrorAction SilentlyContinue } |
    Select-Object -First 1
if (-not $source -or -not (Test-Path -LiteralPath (Join-Path $source.FullName 'msvcp140.dll'))) {
    throw 'Cannot find the Microsoft x64 CRT redistributable DLLs in the Visual Studio installation.'
}

$destination = Join-Path $PSScriptRoot '../app/resources/msvc'
Get-ChildItem -LiteralPath $destination -Filter '*.dll' -File | Remove-Item -Force
Get-ChildItem -LiteralPath $source.FullName -Filter '*.dll' -File | Copy-Item -Destination $destination
Write-Host "Staged the Microsoft x64 CRT from $($source.FullName)"
