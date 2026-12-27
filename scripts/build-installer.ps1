# Builds the Windows installer: target\installer\relay-setup-<version>.exe
# Needs Inno Setup 6 (https://jrsoftware.org/isinfo.php). Run from anywhere:
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $candidates = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) { throw 'Inno Setup 6 (ISCC.exe) was not found. Install it from https://jrsoftware.org/isinfo.php' }

Push-Location $root
try {
    if (-not $SkipBuild) {
        cargo build --release -p relay-desktop
        if ($LASTEXITCODE -ne 0) { throw 'The release build failed.' }
    }
    $manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
    if ($manifest -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
        throw 'The version was not found in Cargo.toml.'
    }
    $version = $Matches[1]
    & $iscc "/DAppVersion=$version" "/DRoot=$root" (Join-Path $root 'scripts\relay.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
    $setup = Join-Path $root "target\installer\relay-setup-$version.exe"
    $hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
    "$hash  relay-setup-$version.exe" | Set-Content -Encoding ascii "$setup.sha256"
    Write-Host "Installer: $setup"
    Write-Host "SHA-256:   $hash"
} finally {
    Pop-Location
}
