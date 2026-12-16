$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
npm.cmd --prefix frontend run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:PRIVACYGATE_DESKTOP='1'
cargo run --locked -p privacygate
exit $LASTEXITCODE
