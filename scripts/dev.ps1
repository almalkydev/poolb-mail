<#
.SYNOPSIS
    Starts Poolb Mail in live hot-reload mode on Windows.
    Frontend (React/Tailwind/TS) changes update in <100ms with zero Rust recompile.
    Rust changes recompile incrementally and restart automatically.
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
    Write-Host "Starting Poolb Mail live dev mode (instant UI hot-reload)..." -ForegroundColor Cyan
    pnpm --dir apps/desktop tauri dev
} finally {
    Pop-Location
}
