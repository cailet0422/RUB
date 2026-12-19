# Run build.ps1 first. GStreamer for MSVC is an external runtime prerequisite.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$out = "dist"
$release = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR "release" } else { "target\release" }
$work = Join-Path ([IO.Path]::GetTempPath()) ("rub-package-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $out -Force | Out-Null
$zips = @()
try {
    foreach ($mode in @("Setup", "portable")) {
        $folder = Join-Path $work "$mode\RUB"
        New-Item -ItemType Directory -Path $folder -Force | Out-Null
        $exe = if ($mode -eq "Setup") { "RUB-Setup.exe" } else { "rub.exe" }
        Copy-Item -LiteralPath "$release\rub.exe" -Destination (Join-Path $folder $exe)
        foreach ($dll in @("libEGL.dll", "libGLESv2.dll")) {
            Copy-Item -LiteralPath "$release\$dll" -Destination $folder
        }
        if ($mode -eq "portable") { Copy-Item "packaging\RUB-portable.txt" $folder }
        Copy-Item "README.md", "docs", "vendor\servo-paint\LICENSE" $folder -Recurse
        $zip = Join-Path $out "RUB-Servo-v$ver-$mode-windows-x64.zip"
        Compress-Archive -Path $folder -DestinationPath $zip -Force
        $zips += Get-Item -LiteralPath $zip
    }
} finally {
    if (Test-Path $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
$zips | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name } | Set-Content "$out\SHA256SUMS-windows.txt" -Encoding ascii
$zips | Format-Table Name, Length
