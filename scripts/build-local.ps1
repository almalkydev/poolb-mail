<#
.SYNOPSIS
    Fast standalone local Windows build (~10-25s incremental rebuilds using Cargo's dev-release profile).
    Outputs a ready-to-run poolb-desktop.exe (with WebView2Loader.dll) to:
        <repo>\dist-local\poolb-desktop.exe
.PARAMETER Run
    Automatically launch Poolb Mail after building.
.PARAMETER SkipFrontend
    Skip rebuilding the React frontend if you only edited Rust code.
#>
param(
    [switch]$Run,
    [switch]$SkipFrontend
)

$ErrorActionPreference = "Stop"
$sw = [System.Diagnostics.Stopwatch]::StartNew()

$repoRoot = Split-Path -Parent $PSScriptRoot
$llvmBin = "e:\DevFiles\.toolchains\llvm-mingw\bin"
if (Test-Path $llvmBin) {
    $env:PATH = "$llvmBin;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
}

Stop-Process -Name poolb-desktop -Force -ErrorAction SilentlyContinue

Push-Location $repoRoot
try {
    if (-not $SkipFrontend) {
        Write-Host "[1/3] Building desktop frontend..." -ForegroundColor Cyan
        pnpm --dir apps/desktop build
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } else {
        Write-Host "[1/3] Skipping frontend build (-SkipFrontend)." -ForegroundColor DarkGray
    }

    Write-Host "[2/3] Compiling poolb-desktop & poolb CLI (fast dev-release profile with embedded UI)..." -ForegroundColor Cyan
    cargo build --profile dev-release --bin poolb-desktop --bin poolb --features tauri/custom-protocol
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[3/3] Staging standalone app + poolb CLI to dist-local\..." -ForegroundColor Cyan
    $outDir = Join-Path $repoRoot "dist-local"
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null

    $exeSrc = Join-Path $repoRoot "target\dev-release\poolb-desktop.exe"
    $cliSrc = Join-Path $repoRoot "target\dev-release\poolb.exe"
    $dllSrc = Join-Path $repoRoot "apps\desktop\src-tauri\resources\WebView2Loader.dll"
    $exeDst = Join-Path $outDir "poolb-desktop.exe"
    $cliDst = Join-Path $outDir "poolb.exe"
    $dllDst = Join-Path $outDir "WebView2Loader.dll"

    Copy-Item -Path $exeSrc -Destination $exeDst -Force
    if (Test-Path $cliSrc) {
        Copy-Item -Path $cliSrc -Destination $cliDst -Force
    }
    if (Test-Path $dllSrc) {
        Copy-Item -Path $dllSrc -Destination $dllDst -Force
    }

    $sw.Stop()
    $sizeMb = [math]::Round((Get-Item $exeDst).Length / 1MB, 2)
    Write-Host ""
    Write-Host "Build ready in $([math]::Round($sw.Elapsed.TotalSeconds, 1))s ($sizeMb MB):" -ForegroundColor Green
    Write-Host "  $exeDst" -ForegroundColor White

    if ($Run) {
        Write-Host "Launching Poolb Mail..." -ForegroundColor Cyan
        Start-Process -FilePath $exeDst -WorkingDirectory $outDir
    }
} finally {
    Pop-Location
}
