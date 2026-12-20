# Packages the release binary as dist\olifant-<version>-windows-<arch>.zip.
# Run on Windows after `cargo build --release -p olifant-app --bin olifant`.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$meta = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
$version = ($meta.packages | Where-Object { $_.name -eq 'olifant-app' }).version
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
cargo build --release -p olifant-app --bin olifant
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
Remove-Item -Recurse -Force dist -ErrorAction SilentlyContinue
$stage = "dist\olifant-$version-windows-$arch"
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\olifant.exe $stage
Copy-Item assets\icon.svg, README.md $stage
$zip = "dist\olifant-$version-windows-$arch.zip"
Compress-Archive -Path $stage -DestinationPath $zip
(Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() + "  " + (Split-Path $zip -Leaf) | Out-File "$zip.sha256" -Encoding ascii
Get-ChildItem dist
