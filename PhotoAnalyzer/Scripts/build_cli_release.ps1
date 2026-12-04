$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$rootDir = (Resolve-Path (Join-Path $scriptDir "..")).Path
$frontendDir = Join-Path $rootDir "web\frontend"
$rustDir = Join-Path $rootDir "rust"

Write-Host "[1/2] Build frontend assets..."
Push-Location $frontendDir
try {
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "Frontend build failed." }
}
finally {
    Pop-Location
}

Write-Host "[2/2] Build standalone CLI with embedded backend..."
Push-Location $rustDir
try {
    cargo build --release --features embed-frontend
    if ($LASTEXITCODE -ne 0) { throw "Rust build failed." }
}
finally {
    Pop-Location
}

$cliPath = Join-Path $rustDir "target\release\photo_analyzer.exe"
if (-not (Test-Path $cliPath)) {
    throw "Expected CLI binary not found: $cliPath"
}

Write-Host ""
Write-Host "CLI build complete."
Write-Host "Artifact: $cliPath"
Write-Host ""
Write-Host "Usage:"
Write-Host "  photo_analyzer.exe                      start the HTTP server (no GUI in this build)"
Write-Host "  photo_analyzer.exe serve --port 8001    start the HTTP server"
Write-Host "  photo_analyzer.exe analyze <path>       analyze photos, export JSON/CSV"
Write-Host "  photo_analyzer.exe dedup <path>         find duplicate filenames"
