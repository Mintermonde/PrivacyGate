param([switch]$ProbeOnly, [switch]$Polza, [switch]$BuildLab)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/../.."
$headers = 'target/rc9-headers'
$required = @{
    'ggml-alloc.h' = 'D114067F9099C4A0E2BBC0625C676D4894D9CF0EA27168EE072C7DE0E71BB51D'
    'ggml-backend.h' = '34464DA4B46314C710CD634626578C6F2A6811431D41EDDAF5E8AA77082FEA2A'
    'ggml-cpu.h' = '316279E004CDEB8E6EF78599ACB602BF79A8ABDF897FED9FD1914808C1518C6E'
    'ggml-opt.h' = '3586DE1BC8A934B5C72339E2B6937B0641E8F149B512231E666F67DE0736EEA2'
    'ggml.h' = '590E00A522B8791235353A8C7388D67FF2FE929554F1834C58528B82AFD67392'
    'gguf.h' = 'E56714AAB702E5CE62EE587A409643C08F7E93E8FBB77F48EF7CC85075F96FA4'
    'llama.h' = 'F07FFBABD3FBE9EF21D97B4D4CE8328D9C2A123CCBF5266F04A3146D70CE4F91'
}
foreach ($file in $required.Keys) {
    if ((Get-FileHash "$headers/$file").Hash -ne $required[$file]) { throw 'Header mismatch' }
}
function CheckPublisher($path) {
    $sig = Get-AuthenticodeSignature $path
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.GetNameInfo('SimpleName',$false) -ne 'Ollama Inc.') {
        throw 'Unexpected publisher'
    }
}
$exe = (Get-Command ollama.exe).Path
CheckPublisher $exe
if (!$Polza -and !$ProbeOnly -and !$BuildLab) {
    $listener = @(Get-NetTCPConnection -LocalPort 11434 -State Listen)
    if ($listener.Count -ne 1 -or $listener[0].LocalAddress -ne '127.0.0.1' -or
        (Get-Process -Id $listener[0].OwningProcess).Path -ne $exe) { throw 'Unexpected listener' }
}
if (Get-NetFirewallProfile | Where-Object Enabled -ne True) { throw 'Firewall inactive' }
$models = "$env:USERPROFILE/.ollama/models"
if ((Get-FileHash "$models/manifests/registry.ollama.ai/library/qwen3/8b").Hash -ne
    'B3D9BA7C899CFD112DF2574C6A91458A70B724C5E4E50DFFFD75574B2D1648E7') { throw 'Manifest mismatch' }
$sha = 'a3de86cd1c132c822487ededd47a324c50491393e6565cd14bafa40d0b8e686f'
g++ -std=c++17 -Wall -static -municode scripts/rc9/launch.cpp -luserenv -ladvapi32 -lws2_32 -o target/rc9-launch.exe
if ($LASTEXITCODE) { throw 'Launcher build failed' }
$run = (New-Item -ItemType Directory ".private/rc9-$([guid]::NewGuid())").FullName
$box = (New-Item -ItemType Directory "$run/box").FullName
try {
    New-Item -ItemType File "$run/probe.sqlite","$run/profile","$run/all-packages" | Out-Null
    icacls "$run/all-packages" /grant '*S-1-15-2-1:R' | Out-Null
    if ($LASTEXITCODE) { throw 'LPAC probe setup failed' }
    $lib = "$(Split-Path $exe)/lib/ollama"
    foreach ($dll in (Get-ChildItem "$lib/*.dll" -Exclude '*server*','*common*','*quantize*','*mtmd*')) {
        Copy-Item $dll.FullName $box
        CheckPublisher "$box/$($dll.Name)"
    }
    if ((Get-FileHash "$box/libllama.dll").Hash -ne
        '8831BE8F308BFDD5971A56412814A7EEBCE2DFC4D504B7944E1A676799313C3E') { throw 'Runtime mismatch' }
    $flags = @()
    if ($BuildLab) { $flags += '-DRC11' }
    g++ -std=c++17 -Wall -static @flags "-I$headers" scripts/rc9/extract.cpp "$box/libllama.dll" "$box/ggml.dll" -lws2_32 -o "$box/extract.exe"
    if ($LASTEXITCODE) { throw 'Worker build failed' }
    if ($BuildLab) {
        Copy-Item "$box/extract.exe" target/rc11-worker.exe -Force
        return
    }
    Copy-Item "$models/blobs/sha256-$sha" "$box/model.gguf"
    if ((Get-FileHash "$box/model.gguf").Hash -ne $sha) { throw 'Weights mismatch' }
    if ($ProbeOnly) {
        python -c "import subprocess,sys; p=subprocess.run(['target/rc9-launch.exe',sys.argv[1]],input=b'',capture_output=True,timeout=90); print('exit',p.returncode,'isolated',b'ISOLATED' in p.stdout,'ready',b'READY' in p.stdout); sys.exit(int(p.returncode!=0 or p.stdout.splitlines()!=[b'ISOLATED',b'READY']))" $run
    } else {
        $env:RC9_RUN = $run
        if ($Polza) {
            if ($env:RC9_POLZA -ne 'approved-5-rub') { throw 'Paid series disabled' }
            cargo test --locked -p privacygate profiles::windows::rc9_polza -- --ignored --exact --nocapture
        } else {
            cargo test --locked -p gateway rc9::experiment -- --ignored --exact --nocapture
        }
    }
    if ($LASTEXITCODE) { throw 'RC9 gate failed' }
} finally {
    Remove-Item Env:RC9_RUN -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force -LiteralPath $box
}
