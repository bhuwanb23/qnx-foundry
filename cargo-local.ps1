# Run cargo with CARGO_HOME inside this folder (keeps C: free).
# Usage: .\cargo-local.ps1 build -p foundry-core
$env:CARGO_HOME = Join-Path $PSScriptRoot ".cargo-home"
New-Item -ItemType Directory -Force -Path $env:CARGO_HOME | Out-Null
cargo @args
exit $LASTEXITCODE
