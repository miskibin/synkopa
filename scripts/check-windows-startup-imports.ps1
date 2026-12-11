param(
    [Parameter(Mandatory)][string]$Executable,
    [string]$CrtDirectory = (Join-Path $PSScriptRoot '../app/resources/msvc')
)

$ErrorActionPreference = 'Stop'
$reader = Join-Path $env:LIBCLANG_PATH 'llvm-readobj.exe'
$crtPattern = '^(msvcp140(?:_\w+)?|concrt140|vccorlib140|vcomp140|vcruntime140(?:_\w+)?)\.dll$'

function Get-Imports([string]$Path) {
    $output = & $reader --coff-imports $Path
    if ($LASTEXITCODE -ne 0) { throw "Cannot inspect DLL imports of $Path" }
    $output | ForEach-Object {
        if ($_ -match '^\s*Name:\s+([^\s]+\.dll)\s*$') { $Matches[1] }
    }
}

$imports = @(Get-Imports $Executable)
if (-not $imports) { throw "No DLL imports found in $Executable" }
$blocked = $imports | Where-Object { $_ -match '^(directml|onnxruntime(?:_providers_\w+)?)\.dll$' }
if ($blocked) { throw "Optional DLLs still linked at Windows startup: $($blocked -join ', ')" }

# A native (ASIO, C++) dependency may link MSVC even if ONNX is loaded
# on demand. Check the transitive CRT DLLs as well as direct imports.
$pending = [System.Collections.Generic.Queue[string]]::new()
$seen = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($dll in $imports) { if ($dll -match $crtPattern) { $pending.Enqueue($dll) } }
while ($pending.Count -gt 0) {
    $dll = $pending.Dequeue()
    if (-not $seen.Add($dll)) { continue }
    $path = Join-Path $CrtDirectory $dll
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "$Executable requires $dll at startup, but it is missing from $CrtDirectory"
    }
    foreach ($dependency in (Get-Imports $path)) {
        if ($dependency -match $crtPattern) { $pending.Enqueue($dependency) }
    }
}
Write-Host "No ONNX or DirectML startup imports; all linked Visual C++ runtime DLLs are present for $Executable"
