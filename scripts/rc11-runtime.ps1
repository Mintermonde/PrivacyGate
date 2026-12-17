$ErrorActionPreference = 'Stop'
$run = $env:PG_LAB_RUN
$box = Join-Path $run 'box'
$lib = Join-Path $env:PG_LAB_OLLAMA 'lib/ollama'
if (Get-NetFirewallProfile | Where-Object Enabled -ne True) { throw 'Firewall inactive' }
New-Item -ItemType File "$run/probe.sqlite","$run/profile","$run/protected","$run/all-packages" | Out-Null
& "$env:SystemRoot\System32\icacls.exe" "$run/all-packages" /grant '*S-1-15-2-1:R' | Out-Null
if ($LASTEXITCODE) { throw 'ACL' }
foreach ($dll in (Get-ChildItem -LiteralPath $lib -File -Filter '*.dll')) {
    if ($dll.Name -match 'server|common|quantize|mtmd') { continue }
    Copy-Item -LiteralPath $dll.FullName -Destination $box
    $sig = Get-AuthenticodeSignature -LiteralPath (Join-Path $box $dll.Name)
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'Ollama Inc.') {
        throw 'Publisher'
    }
}
if ((Get-FileHash "$box/libllama.dll").Hash -ne
    '8831BE8F308BFDD5971A56412814A7EEBCE2DFC4D504B7944E1A676799313C3E') { throw 'Runtime' }
$sha = 'a3de86cd1c132c822487ededd47a324c50491393e6565cd14bafa40d0b8e686f'
Copy-Item -LiteralPath "$env:USERPROFILE/.ollama/models/blobs/sha256-$sha" -Destination "$box/model.gguf"
if ((Get-FileHash "$box/model.gguf").Hash -ne $sha) { throw 'Weights' }
