# Fetch and verify the ASIO SDK before asio-sys can download it itself.
$ErrorActionPreference = 'Stop'
$sdk = Join-Path $env:RUNNER_TEMP 'asio_sdk'
$zip = Join-Path $env:RUNNER_TEMP 'asiosdk.zip'
$staging = Join-Path $env:RUNNER_TEMP 'asio_extract'
$ready = $false
for ($try = 1; $try -le 3; $try++) {
    try {
        foreach ($p in @($sdk, $staging, $zip)) {
            if (Test-Path $p) { Remove-Item -Recurse -Force $p }
        }
        Invoke-WebRequest -Uri 'https://www.steinberg.net/asiosdk' -OutFile $zip -MaximumRetryCount 3 -RetryIntervalSec 10
        Expand-Archive -Path $zip -DestinationPath $staging -Force
        $root = (Get-ChildItem $staging -Directory | Where-Object Name -like 'asio*' | Select-Object -First 1).FullName
        if (-not $root) { throw 'The archive holds no asio* directory' }
        Move-Item $root $sdk
        foreach ($file in @('common/asio.h', 'common/asiosys.h', 'host/asiodrivers.h', 'host/pc/asiolist.h')) {
            if (-not (Test-Path (Join-Path $sdk $file) -PathType Leaf)) { throw "SDK missing $file" }
        }
        $ready = $true
        Write-Host "ASIO SDK ready at $sdk (attempt $try)"
        break
    } catch {
        Write-Warning "ASIO SDK attempt $try failed: $_"
    }
}
if (-not $ready) { throw 'No verified ASIO SDK after 3 attempts' }

# New SDK headers include paths relative to the SDK root (e.g. host/pc/asiolist.h).
# asio-sys 0.4.0 only adds host, common and host/pc, not the SDK root.
# Supply it both to cc-rs (C++ compilation) and bindgen (Clang parsing).
$include = '-I"' + ($sdk -replace '\\', '/') + '"'
"CC_SHELL_ESCAPED_FLAGS=1" >> $env:GITHUB_ENV
"CXXFLAGS=$($env:CXXFLAGS) $include" >> $env:GITHUB_ENV
# The runner's newest MSVC STL rejects the installed libclang ("expected Clang 22 or newer"); the
# bindings only parse headers, so the version check is waived for bindgen alone.
"BINDGEN_EXTRA_CLANG_ARGS=$($env:BINDGEN_EXTRA_CLANG_ARGS) $include -D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH" >> $env:GITHUB_ENV
"CPAL_ASIO_DIR=$sdk" >> $env:GITHUB_ENV
