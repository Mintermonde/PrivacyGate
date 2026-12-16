$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
if (!(rustc -vV | Select-String '^host: x86_64-pc-windows-gnu$')) { throw 'Use the x86_64-pc-windows-gnu toolchain' }
Get-Command windres.exe,objdump.exe -ErrorAction Stop | Out-Null
npm.cmd --prefix frontend ci --no-audit --no-fund
if ($LASTEXITCODE) { exit $LASTEXITCODE }
npm.cmd --prefix frontend run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo build --locked --profile distribution --features standalone --bin privacygate
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$src = Get-Item target/distribution/privacygate.exe
$version = $src.VersionInfo.ProductVersion
if ($version -ne '1.0.0-rc.1') { throw 'Missing or stale Windows version resource' }
$imports = objdump.exe -p $src.FullName | Select-String 'DLL Name:\s*(\S+)' | ForEach-Object { $_.Matches[0].Groups[1].Value }
if ($LASTEXITCODE -or !$imports -or ($imports | Where-Object { $_ -notmatch '^(api-ms-win-|ext-ms-win-)' -and !(Test-Path "$env:SystemRoot\System32\$_") })) {
    throw 'Check non-system runtime dependencies'
}
$dir = New-Item -ItemType Directory -Force "dist/v$version"
$file = Join-Path $dir.FullName 'PrivacyGate.exe'
Copy-Item $src.FullName $file -Force
$hash = (Get-FileHash $file -Algorithm SHA256).Hash
"$hash  PrivacyGate.exe" | Set-Content "$file.sha256" -Encoding ASCII
[pscustomobject]@{File=$file; Bytes=$src.Length; SHA256=$hash} | Format-List
