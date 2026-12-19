# Run from an x64 Visual Studio developer shell with Rust MSVC and GStreamer.
[CmdletBinding()]
param([switch]$DebugBuild, [switch]$RunTests)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$gst = $env:GSTREAMER_1_0_ROOT_MSVC_X86_64
if (-not $gst) { $gst = "C:\gstreamer\1.0\msvc_x86_64" }
if (-not (Test-Path "$gst\bin\gst-inspect-1.0.exe")) {
    throw "Install the GStreamer MSVC x86_64 runtime and development packages first."
}
$env:PATH = "$gst\bin;$env:PATH"
$env:PKG_CONFIG_PATH = "$gst\lib\pkgconfig;$env:PKG_CONFIG_PATH"
if (Test-Path "$gst\bin\pkg-config.exe") { $env:PKG_CONFIG = "$gst\bin\pkg-config.exe" }
if (-not $env:LIBCLANG_PATH -and (Test-Path "$env:ProgramFiles\LLVM\bin\libclang.dll")) {
    $env:LIBCLANG_PATH = "$env:ProgramFiles\LLVM\bin"
}
# clang-sys loads libclang.dll using LIBCLANG_PATH, while bindgen asks
# clang.exe for its include paths. The VS developer shell can place a
# different major version of clang on PATH, breaking intrinsic headers.
if ($env:LIBCLANG_PATH) {
    $llvm = $env:LIBCLANG_PATH
    if (Test-Path -LiteralPath $llvm -PathType Leaf) { $llvm = Split-Path $llvm -Parent }
    $env:CLANG_PATH = Join-Path $llvm "clang.exe"
    if (-not (Test-Path $env:CLANG_PATH)) {
        throw "Install clang.exe beside libclang.dll, or point LIBCLANG_PATH to a full LLVM bin directory."
    }
    $env:PATH = "$llvm;$env:PATH"
    & $env:CLANG_PATH --version
    & $env:CLANG_PATH -print-resource-dir
}
$buildArgs = @("build", "--locked", "--message-format=json-render-diagnostics")
if ($env:RUB_VVDEC_ROOT) {
    $env:PKG_CONFIG_PATH = "$env:RUB_VVDEC_ROOT\lib\pkgconfig;$env:PKG_CONFIG_PATH"
    $buildArgs += @("--features", "fast-vvc")
}
if (-not $DebugBuild) { $buildArgs += "--release" }
# Use this build's Cargo messages. An older target tree can contain multiple
# ANGLE builds with identical file names and incompatible exported functions.
$angle = $null
$exe = $null
& cargo @buildArgs | ForEach-Object {
    $record = $_ | ConvertFrom-Json
    if ($record.reason -eq "build-script-executed" -and $record.package_id -match "#mozangle@") {
        if (Test-Path (Join-Path $record.out_dir "libEGL.dll")) { $angle = $record.out_dir }
    } elseif ($record.reason -eq "compiler-artifact" -and $record.target.name -eq "rub" -and $record.executable) {
        $exe = $record.executable
    }
}
if ($LASTEXITCODE -ne 0 -or -not $exe) { throw "cargo build failed" }
if (-not $angle) { throw "Cargo did not report the MSVC ANGLE build output" }
$dir = Split-Path $exe -Parent
foreach ($dll in @("libEGL.dll", "libGLESv2.dll")) {
    Copy-Item -LiteralPath (Join-Path $angle $dll) -Destination $dir -Force
}
$report = Join-Path $dir ("media-" + [Guid]::NewGuid().ToString("N") + ".json")
$probe = Start-Process -FilePath $exe -ArgumentList @("--media-info", "--output", ('"' + $report + '"')) -PassThru -Wait
if ($probe.ExitCode -ne 0 -or -not (Test-Path $report)) { throw "RUB media probe failed with exit code $($probe.ExitCode)" }
Get-Content -LiteralPath $report -Raw
Remove-Item -LiteralPath $report
if ($RunTests) {
    $env:PATH = "$dir;$env:PATH"
    $testArgs = @("test", "--locked")
    if ($env:RUB_VVDEC_ROOT) { $testArgs += @("--features", "fast-vvc") }
    if (-not $DebugBuild) { $testArgs += "--release" }
    & cargo @testArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
}
Write-Host "RUB is ready in $dir"
