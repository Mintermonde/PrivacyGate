$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
cargo fmt --all -- --check
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo clippy --workspace --all-targets -- -D warnings
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo test --workspace
if ($LASTEXITCODE) { exit $LASTEXITCODE }
npm.cmd --prefix frontend test
exit $LASTEXITCODE
