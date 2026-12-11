param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
$reader = Join-Path $env:LIBCLANG_PATH 'llvm-readobj.exe'
$imports = & $reader --coff-imports $Executable
if ($LASTEXITCODE -ne 0) { throw "Cannot inspect DLL imports of $Executable" }
if (-not ($imports -match '^\s*Name:\s+.*\.dll\s*$')) { throw "No DLL imports found in $Executable" }
$blocked = $imports | Where-Object {
    $_ -match '^\s*Name:\s+(directml|onnxruntime(?:_providers_\w+)?|msvcp140(?:_\d+)?|vcruntime140(?:_\d+)?)\.dll\s*$'
}
if ($blocked) { throw "Optional DLLs still linked at Windows startup: $($blocked -join ', ')" }
Write-Host "No ONNX, DirectML or Visual C++ startup imports in $Executable"
