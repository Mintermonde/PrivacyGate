param([switch]$OpenBrowser)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$exe = Get-Item dist/v1.0.0-rc.1/PrivacyGate.exe
if ((Get-FileHash $exe.FullName).Hash -cne ((Get-Content "$($exe.FullName).sha256") -split ' ')[0]) { throw 'Invalid checksum' }
$dir = New-Item -ItemType Directory -Path ".private/rc-$([guid]::NewGuid())"
Copy-Item $exe.FullName $dir.FullName
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = Join-Path $dir.FullName 'PrivacyGate.exe'
$start.WorkingDirectory = $dir.FullName
$start.UseShellExecute = $false
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
foreach($name in @($start.EnvironmentVariables.Keys)){
    if ($name -match '^(CLOUD_|PRIVACYGATE_|POLZA_|REFERENCE_DATE$)') { $start.EnvironmentVariables.Remove($name) }
}
$start.EnvironmentVariables['LOCALAPPDATA'] = $dir.FullName
$start.EnvironmentVariables['PRIVACYGATE_DESKTOP'] = if ($OpenBrowser) {'1'} else {'0'}
$start.EnvironmentVariables['CLOUD_PROVIDER'] = 'mock'
$start.EnvironmentVariables['PRIVACYGATE_TOKEN'] = [guid]::NewGuid().ToString('N')
$headers = @{ Authorization="Bearer $($start.EnvironmentVariables['PRIVACYGATE_TOKEN'])" }
$busy = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$busy.Start()
$start.EnvironmentVariables['PRIVACYGATE_PORT'] = [string]$busy.LocalEndpoint.Port
try {
    foreach($pass in 1,2){
        $server = [Diagnostics.Process]::Start($start)
        try {
            for($i=0;$i -lt 50;$i++){
                if ($server.HasExited) { throw 'Release startup failed' }
                $listeners = @(Get-NetTCPConnection -OwningProcess $server.Id -State Listen -ErrorAction SilentlyContinue)
                if ($listeners.Count) { break }
                Start-Sleep -Milliseconds 150
            }
            if ($listeners.Count -ne 1 -or $listeners[0].LocalAddress -ne '127.0.0.1' -or $listeners[0].LocalPort -eq $busy.LocalEndpoint.Port) { throw 'Invalid listener' }
            $url = "http://127.0.0.1:$($listeners[0].LocalPort)"
            $page = Invoke-WebRequest $url -UseBasicParsing
            if ($page.Headers['Content-Security-Policy'] -notlike "*connect-src 'self'*" -or $page.Content -notmatch 'src="(/assets/[^"]+\.js)"') { throw 'Missing embedded UI or CSP' }
            $js = Invoke-WebRequest "$url$($Matches[1])" -UseBasicParsing
            if ($js.RawContentLength -lt 10000) { throw 'Missing embedded JS' }
            try { Invoke-RestMethod "$url/api/chats" | Out-Null; throw 'Anonymous API allowed' }
            catch { if ([int]$_.Exception.Response.StatusCode -ne 401) { throw 'Unexpected authorization response' } }
            $health = Invoke-RestMethod "$url/api/health" -Headers $headers
            if ($health.connected -or $health.provider -ne 'mock' -or $health.attempts) { throw 'Unexpected startup configuration' }
            $chats = Invoke-RestMethod "$url/api/chats" -Headers $headers
            if ($pass -eq 1) {
                $chat = Invoke-RestMethod "$url/api/chats" -Method Post -Headers $headers
                Invoke-RestMethod "$url/api/chats/$($chat.id)" -Method Patch -Headers $headers -ContentType application/json -Body '{"title":"Synthetic RC"}' | Out-Null
                if ($OpenBrowser) {
                    do {
                        $line = $server.StandardOutput.ReadLineAsync()
                        if (!$line.Wait(20000) -or $null -eq $line.Result) { throw 'Browser sign-in not confirmed' }
                    } until ($line.Result.Contains('Desktop session authenticated'))
                    'PASS: default browser authenticated with desktop session'
                }
                $start.EnvironmentVariables['PRIVACYGATE_DESKTOP']='0'
            } elseif ($chats.Count -ne 2 -or $chats.title -notcontains 'Synthetic RC') { throw 'Chat did not survive restart' }
            $server.StandardInput.WriteLine('exit')
            if (!$server.WaitForExit(10000) -or $server.ExitCode) { throw 'Shutdown failed' }
        } finally {
            if (!$server.HasExited) { $server.Kill() }
            $server.Dispose()
        }
    }
    $root = Join-Path $dir.FullName 'PrivacyGate'
    if (!(Get-Acl $root).AreAccessRulesProtected -or (Test-Path "$root/.private/access-token")) { throw 'Unexpected profile protection' }
    'PASS: checksum, isolated EXE, busy port, loopback, embedded UI, authorization, offline Mock, persisted chat, ACL, shutdown'
} finally {
    $busy.Stop()
    Remove-Item -LiteralPath $dir.FullName -Recurse -Force
}
