$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
npm.cmd --prefix frontend run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo build --workspace --locked --release
exit $LASTEXITCODE
