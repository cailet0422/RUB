# Disposable Windows CI runner only. Pin both the runtime and the developer kit.
$ErrorActionPreference = "Stop"
$base = "https://gstreamer.freedesktop.org/data/pkg/windows/1.26.11/msvc"
$packages = [ordered]@{
    "gstreamer-1.0-msvc-x86_64-1.26.11.msi" = "31cbc21fa0950b5c1e79c80959b2799805cb05a7a35953a13a9f790776137605"
    "gstreamer-1.0-devel-msvc-x86_64-1.26.11.msi" = "af0a0720692052aaf5fb0cf2847ef34a87016ef0f914328d516f049e6c86f587"
}
foreach ($pkg in $packages.GetEnumerator()) {
    $msi = Join-Path $env:RUNNER_TEMP $pkg.Key
    Invoke-WebRequest -Uri "$base/$($pkg.Key)" -OutFile $msi
    if ((Get-FileHash -LiteralPath $msi -Algorithm SHA256).Hash -ne $pkg.Value) {
        throw "Unexpected SHA-256 for $($pkg.Key)"
    }
    $process = Start-Process msiexec.exe -ArgumentList @("/i", ('"' + $msi + '"'), "/qn", "/norestart", "ADDLOCAL=ALL", "INSTALLDIR=C:\gstreamer") -PassThru -Wait
    if ($process.ExitCode -notin 0, 3010) { throw "GStreamer installation failed with $($process.ExitCode)" }
}
$root = [Environment]::GetEnvironmentVariable("GSTREAMER_1_0_ROOT_MSVC_X86_64", "Machine")
if (-not $root) { $root = "C:\gstreamer\1.0\msvc_x86_64" }
"GSTREAMER_1_0_ROOT_MSVC_X86_64=$root" | Out-File -FilePath $env:GITHUB_ENV -Append -Encoding utf8
