$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
if (!(Test-Path .private/uchebnye-dannye/company.sqlite)) {
    if (!(Test-Path uchebnye-dannye-v2.zip)) { throw 'Place uchebnye-dannye-v2.zip at repository root.' }
    Expand-Archive -LiteralPath uchebnye-dannye-v2.zip -DestinationPath .private
}
npm.cmd --prefix frontend ci
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo fetch --locked
exit $LASTEXITCODE
