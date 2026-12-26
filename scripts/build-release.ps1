<#
.SYNOPSIS
    Full production Windows build (NSIS installer + poolb.exe CLI) using `[profile.release]`.
#>
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$llvmBin = "e:\DevFiles\.toolchains\llvm-mingw\bin"
if (Test-Path $llvmBin) {
    $env:PATH = "$llvmBin;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
}

Stop-Process -Name poolb-desktop -Force -ErrorAction SilentlyContinue

Push-Location $repoRoot
try {
    Write-Host "[1/2] Building production Tauri NSIS installer..." -ForegroundColor Cyan
    pnpm --dir apps/desktop tauri build --bundles nsis
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[2/2] Building production poolb.exe CLI..." -ForegroundColor Cyan
    cargo build --release -p poolb-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host ""
    Write-Host "Production artifacts:" -ForegroundColor Green
    Get-ChildItem "target\release\bundle\nsis\*.exe" | ForEach-Object {
        Write-Host "  Installer: $($_.FullName)" -ForegroundColor White
    }
    Write-Host "  CLI:       $(Join-Path $repoRoot 'target\release\poolb.exe')" -ForegroundColor White
} finally {
    Pop-Location
}
