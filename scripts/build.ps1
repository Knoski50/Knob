$ErrorActionPreference = 'Stop'
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "Install Rust (MSVC toolchain) and Visual Studio Build Tools first: https://rustup.rs/"
    }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Knob compilation failed." }
    Write-Host "Built: $PWD\target\release\knob.exe"
} finally { Pop-Location }
