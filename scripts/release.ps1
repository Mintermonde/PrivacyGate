param([switch]$Browser)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
if (!(rustc -vV | Select-String '^host: x86_64-pc-windows-gnu$')) { throw 'Use the x86_64-pc-windows-gnu toolchain' }
Get-Command windres.exe,objdump.exe -ErrorAction Stop | Out-Null
npm.cmd --prefix frontend ci --no-audit --no-fund
if ($LASTEXITCODE) { exit $LASTEXITCODE }
npm.cmd --prefix frontend run build
if ($LASTEXITCODE) { exit $LASTEXITCODE }
python -B scripts/rc11_oracle.py build
if ($LASTEXITCODE) { throw 'Synthetic fixture failed' }
powershell -NoProfile -File scripts/rc9/prototype.ps1 -BuildLab
if ($LASTEXITCODE) { throw 'Isolated worker build failed' }
$feature = if ($Browser) { 'standalone,lab' } else { 'native,lab' }
cargo build --locked --profile distribution --features $feature --bin privacygate
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$src = Get-Item target/distribution/privacygate.exe
$version = $src.VersionInfo.ProductVersion
if ($version -ne '1.0.0-rc.13') { throw 'Missing or stale Windows version resource' }
$imports = objdump.exe -p $src.FullName | Select-String 'DLL Name:\s*(\S+)' | ForEach-Object { $_.Matches[0].Groups[1].Value }
if ($LASTEXITCODE -or !$imports -or ($imports | Where-Object { $_ -notmatch '^(api-ms-win-|ext-ms-win-)' -and $_ -ne 'WebView2Loader.dll' -and !(Test-Path "$env:SystemRoot\System32\$_") })) {
    throw 'Check non-system runtime dependencies'
}
$mode = if ($Browser) { 'browser' } else { 'desktop' }
$dir = New-Item -ItemType Directory -Force "dist/v$version/$mode"
if (!$Browser) {
    $loader = Get-Item target/distribution/WebView2Loader.dll
    $signature = Get-AuthenticodeSignature $loader.FullName
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') { throw 'Invalid WebView2 loader' }
    Copy-Item $loader.FullName $dir.FullName -Force
}
$file = Join-Path $dir.FullName 'PrivacyGate.exe'
Copy-Item $src.FullName $file -Force
$hash = (Get-FileHash $file -Algorithm SHA256).Hash
"$hash  PrivacyGate.exe" | Set-Content "$file.sha256" -Encoding ASCII
if (!$Browser) {
    $zip = "dist/v$version/PrivacyGate-$version-x64.zip"
    Compress-Archive -LiteralPath $file, "$($dir.FullName)/WebView2Loader.dll" -DestinationPath $zip -Force
    "$((Get-FileHash $zip).Hash)  $(Split-Path $zip -Leaf)" | Set-Content "$zip.sha256" -Encoding ASCII
    @("$hash  desktop/PrivacyGate.exe", "$((Get-FileHash $loader.FullName).Hash)  desktop/WebView2Loader.dll", "$((Get-FileHash $zip).Hash)  $(Split-Path $zip -Leaf)") | Set-Content "dist/v$version/SHA256SUMS.txt" -Encoding ASCII
}
[pscustomobject]@{File=$file; Bytes=$src.Length; SHA256=$hash} | Format-List
