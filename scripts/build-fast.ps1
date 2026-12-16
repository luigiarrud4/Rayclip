param(
    [switch]$NoTimings
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$manifest = Join-Path $repoRoot 'src-tauri\Cargo.toml'
$cacheRoot = Join-Path $env:LOCALAPPDATA 'RayclipBuildCache'
$sccacheLocal = Join-Path $env:LOCALAPPDATA 'RayclipBuildTools\sccache.exe'

$sccacheCommand = Get-Command sccache.exe -ErrorAction SilentlyContinue
$sccache = if (Test-Path -LiteralPath $sccacheLocal) {
    $sccacheLocal
} elseif ($sccacheCommand) {
    $sccacheCommand.Source
} else {
    $null
}

if ($sccache) {
    New-Item -ItemType Directory -Path $cacheRoot -Force | Out-Null
    $env:RUSTC_WRAPPER = $sccache
    $env:SCCACHE_DIR = Join-Path $cacheRoot 'sccache'
    $env:SCCACHE_CACHE_SIZE = '5G'
    $env:SCCACHE_ALLOW_INCREMENTAL = '1'
    $env:SCCACHE_ERROR_LOG = Join-Path $cacheRoot 'sccache-error.log'
    New-Item -ItemType Directory -Path $env:SCCACHE_DIR -Force | Out-Null

    Write-Host "Cache de compilacao: $sccache"
} else {
    Write-Warning 'sccache nao encontrado. O perfil rapido ainda funciona, mas sem cache de compilacao.'
}

Push-Location (Split-Path -Parent $manifest)
try {
    $cargoArgs = @('build', '--manifest-path', $manifest, '--profile', 'fast-release')
    if (-not $NoTimings) {
        $cargoArgs += '--timings'
    }

    & cargo @cargoArgs
    $buildExitCode = $LASTEXITCODE
} finally {
    Pop-Location
}

if ($sccache) {
    Write-Host "`nEstatisticas do cache:"
    & $sccache --show-stats
}

if ($buildExitCode -ne 0) {
    exit $buildExitCode
}

Write-Host "`nBuild rapido concluido: src-tauri\target\fast-release\rayclip.exe"
