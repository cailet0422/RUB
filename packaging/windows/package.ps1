# Run build.ps1 and bundle.ps1 first. The single-file beta contains its own
# engine, ANGLE and GStreamer runtime. Only its outer name selects setup mode.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($ver -notmatch '^\d+\.\d+\.\d+-beta\.\d+$') { throw "Expected a numbered beta version" }
$out = "dist"
$release = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR "release" } else { "target\release" }
$bundle = Join-Path $release "rub-beta.exe"
if (-not (Test-Path $bundle -PathType Leaf)) { throw "Run bundle.ps1 before packaging" }
$work = Join-Path ([IO.Path]::GetTempPath()) ("rub-package-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $out -Force | Out-Null
$assets = @("rub-beta.exe", "RUB-Setup-v$ver-windows-x64.exe", "RUB-v$ver-portable-windows-x64.zip")
try {
    $folder = Join-Path $work "RUB"
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    Copy-Item -LiteralPath $bundle -Destination (Join-Path $folder "rub.exe")
    Copy-Item "packaging\RUB-portable.txt", "README.md", "docs", "packaging\windows\launcher\NOTICE.txt", "packaging\windows\launcher\licenses" $folder -Recurse
    Copy-Item "vendor\servo-paint\LICENSE" "$folder\licenses\Servo-MPL.txt"
    $rev = git rev-parse HEAD
    if ($LASTEXITCODE -eq 0) {
        "https://github.com/cailet0422/RUB/tree/$rev" | Set-Content "$folder\SOURCE.txt" -Encoding ascii
    }
    Compress-Archive -Path $folder -DestinationPath (Join-Path $out $assets[2]) -Force
    foreach ($name in $assets[0..1]) { Copy-Item -LiteralPath $bundle -Destination (Join-Path $out $name) -Force }
} finally {
    if (Test-Path $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
$assets | ForEach-Object {
    $file = Get-Item -LiteralPath (Join-Path $out $_)
    "{0}  {1}" -f (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLower(), $file.Name
} | Set-Content "$out\SHA256SUMS-windows.txt" -Encoding ascii
Get-Content "$out\SHA256SUMS-windows.txt"
