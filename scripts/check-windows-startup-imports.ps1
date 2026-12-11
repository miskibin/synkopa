param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
$reader = Join-Path $env:LIBCLANG_PATH 'llvm-readobj.exe'
$imports = & $reader --coff-imports $Executable
if ($LASTEXITCODE -ne 0) { throw "Cannot inspect DLL imports of $Executable" }
if (-not ($imports -match '^s*Name:s+.*.dlls*$')) { throw "No DLL imports found in $Executable" }
$blocked = $imports | Where-Object {
    $_ -match '^s*Name:s+(directml|onnxruntime(?:_providers_w+)?|msvcp140(?:_d+)?|vcruntime140(?:_d+)?).dlls*$'
}
if ($blocked) { throw "Optional DLLs still linked at Windows startup: $($blocked -join ', ')" }
Write-Host "No ONNX, DirectML or Visual C++ startup imports in $Executable"
