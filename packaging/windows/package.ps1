# Builds the Windows release files from target\release\rub.exe:
#   dist\rub.exe                                   single exe (used by the auto updater)
#   dist\RUB-Setup-v<ver>-windows-x64.exe          installer (the same exe; the name makes it install)
#   dist\RUB-v<ver>-portable-windows-x64.zip       portable folder (data stays inside)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$out = "dist"
if (Test-Path $out) { Remove-Item -LiteralPath $out -Recurse -Force }
New-Item -ItemType Directory $out | Out-Null
Copy-Item target\release\rub.exe "$out\rub.exe"
Copy-Item target\release\rub.exe "$out\RUB-Setup-v$ver-windows-x64.exe"
$p = "$out\portable\RUB"
New-Item -ItemType Directory $p -Force | Out-Null
Copy-Item target\release\rub.exe "$p\rub.exe"
Copy-Item packaging\RUB-portable.txt, README.md $p
Compress-Archive -Path "$out\portable\RUB" -DestinationPath "$out\RUB-v$ver-portable-windows-x64.zip" -Force
Remove-Item -LiteralPath "$out\portable" -Recurse -Force
Get-ChildItem $out -File | ForEach-Object { "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name } | Set-Content "$out\SHA256SUMS-windows.txt" -Encoding ascii
Get-ChildItem $out | Format-Table Name, Length
