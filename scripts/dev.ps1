$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
npm.cmd --prefix frontend run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo run --locked -p privacygate
exit $LASTEXITCODE
