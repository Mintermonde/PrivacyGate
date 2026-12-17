param([switch]$Lab)
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$release = (Resolve-Path dist/v1.0.0-rc.12).Path
$exe = Get-Item "$release/desktop/PrivacyGate.exe"
if ((Get-FileHash $exe.FullName).Hash -cne ((Get-Content "$($exe.FullName).sha256") -split ' ')[0]) { throw 'Invalid checksum' }
$checks = Get-Content "$release/SHA256SUMS.txt"
if ($checks.Count -ne 3) { throw 'Missing checksums' }
foreach ($line in $checks) {
    $hash, $name = $line -split '  '
    if ((Get-FileHash "$release/$name").Hash -cne $hash) { throw 'Checksum mismatch' }
}
$dir = New-Item -ItemType Directory -Force -Path "$env:TEMP/opencode/.private/rc-$([guid]::NewGuid())"
Expand-Archive "$release/PrivacyGate-1.0.0-rc.12-x64.zip" -DestinationPath $dir.FullName
if (@(Get-ChildItem $dir.FullName -Force -Recurse).Count -ne 2) { throw 'Unexpected ZIP contents' }
foreach ($name in 'PrivacyGate.exe','WebView2Loader.dll') {
    if ((Get-FileHash "$release/desktop/$name").Hash -cne (Get-FileHash "$($dir.FullName)/$name").Hash) { throw 'Invalid ZIP member' }
}
$profile = "$($dir.FullName)/PrivacyGate/.private"
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = Join-Path $dir.FullName 'PrivacyGate.exe'
$start.WorkingDirectory = $dir.FullName
$start.UseShellExecute = $false
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
foreach($name in @($start.EnvironmentVariables.Keys)){
    if ($name -match '^(CLOUD_|PRIVACYGATE_|POLZA_|WEBVIEW2_|REFERENCE_DATE$)') { $start.EnvironmentVariables.Remove($name) }
}
$start.EnvironmentVariables['LOCALAPPDATA'] = $dir.FullName
if ($Lab) { $start.EnvironmentVariables['PRIVACYGATE_LAB_OLLAMA'] = "$env:LOCALAPPDATA/Programs/Ollama" }
$start.EnvironmentVariables['PATH'] = "$env:SystemRoot\System32"
$start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--remote-debugging-port=0'
$start.EnvironmentVariables['CLOUD_PROVIDER'] = 'mock'
$start.EnvironmentVariables['PRIVACYGATE_TOKEN'] = [guid]::NewGuid().ToString('N')
$headers = @{ Authorization="Bearer $($start.EnvironmentVariables['PRIVACYGATE_TOKEN'])" }
$busy = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
$busy.Start()
$start.EnvironmentVariables['PRIVACYGATE_PORT'] = [string]$busy.LocalEndpoint.Port
try {
    foreach($pass in 1,2,3){
        if ($pass -eq 2) {
            node --no-warnings frontend/tests/webview.mjs seed $profile
            if ($LASTEXITCODE) { throw 'Synthetic schema creation failed' }
        }
        if ($pass -eq 3) { $start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] += ' --force-device-scale-factor=1.25' }
        Remove-Item "$profile/WebView2/EBWebView/DevToolsActivePort" -ErrorAction SilentlyContinue
        $server = [Diagnostics.Process]::Start($start)
        try {
            for($i=0;$i -lt 50;$i++){
                if ($server.HasExited) { throw 'Release startup failed' }
                $listeners = @(Get-NetTCPConnection -OwningProcess $server.Id -State Listen -ErrorAction SilentlyContinue)
                $server.Refresh()
                if ($listeners.Count -and $server.MainWindowTitle -eq 'PrivacyGate' -and (Test-Path "$profile/WebView2/EBWebView/DevToolsActivePort")) { break }
                Start-Sleep -Milliseconds 150
            }
            if ($server.MainWindowTitle -ne 'PrivacyGate') { throw 'Missing desktop window' }
            $children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($server.Id)"
            if ($children.Name -notcontains 'msedgewebview2.exe' -or ($children.Name -match '^(conhost|rundll32|chrome|msedge|firefox|cmd)\.exe$')) { throw 'Unexpected desktop processes' }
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
                $second = [Diagnostics.Process]::Start($start)
                try {
                    if (!$second.WaitForInputIdle(10000)) { throw 'Duplicate instance did not show an error' }
                    $second.Refresh()
                    if ($second.MainWindowTitle -ne 'PrivacyGate' -or (Get-NetTCPConnection -OwningProcess $second.Id -State Listen -ErrorAction SilentlyContinue)) { throw 'Second instance started' }
                    if (!$second.CloseMainWindow() -or !$second.WaitForExit(5000) -or !$second.ExitCode) { throw 'Duplicate instance not rejected' }
                } finally {
                    if (!$second.HasExited) { $second.Kill() }
                    $second.Dispose()
                }
                $chat = Invoke-RestMethod "$url/api/chats" -Method Post -Headers $headers
                Invoke-RestMethod "$url/api/chats/$($chat.id)" -Method Patch -Headers $headers -ContentType application/json -Body '{"title":"Synthetic RC"}' | Out-Null
            } elseif ($chats.Count -ne $pass -or $chats.title -notcontains 'Synthetic RC') { throw 'Chat did not survive restart' }
            $mode = if ($Lab -and $pass -eq 1) { 'lab' } else { 'standard' }
            if ($mode -eq 'lab') {
                if (!$health.lab) { throw 'Lab unavailable' }
                foreach ($conflict in 'none','X-Chat-Id','X-Database-Id','X-Provider-Revision') {
                    $probe = $headers.Clone()
                    if ($conflict -ne 'none') {
                        $probe['X-PrivacyGate-Lab'] = 'synthetic'
                        $probe[$conflict] = 'synthetic'
                    }
                    $reply = Invoke-RestMethod "$url/api/lab/query" -Headers $probe -Method Post -ContentType application/json -Body '{"question":"\u041f\u043e\u043a\u0430\u0436\u0438 \u043c\u0430\u0440\u0436\u0438\u043d\u0430\u043b\u044c\u043d\u043e\u0441\u0442\u044c \u0437\u0430 \u043c\u0430\u0439"}'
                    if ($reply.status -ne 'blocked' -or $reply.rows.Count -or $reply.trace.Count) { throw 'Unexpected lab access' }
                }
            }
            node --no-warnings frontend/tests/webview.mjs $pass $profile $url $busy.LocalEndpoint.Port $mode
            if ($busy.Pending()) { throw 'Connected to occupied port' }
            if ($LASTEXITCODE) { throw 'WebView2 checks failed' }
            if ($mode -eq 'lab') {
                if ((Invoke-RestMethod "$url/api/health" -Headers $headers).attempts) { throw 'Unexpected provider call' }
                $result = ".private/rc11-$([guid]::NewGuid()).json"
                Copy-Item "$profile/lab.json" $result
                python -B scripts/rc11_oracle.py check $result
                $failed = $LASTEXITCODE
            }
            if ($pass -eq 2) {
                Add-Type -AssemblyName UIAutomationClient
                $window = [Windows.Automation.AutomationElement]::FromHandle($server.MainWindowHandle)
                $pattern = $window.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern)
                if ($pattern.Current.WindowVisualState -ne 'Minimized') { throw 'Minimize failed' }
                $pattern.SetWindowVisualState('Normal')
            }
            if ($pass -ne 3 -and !$server.CloseMainWindow()) { throw 'Close failed' }
            if (!$server.WaitForExit(10000) -or $server.ExitCode) { throw 'Shutdown failed' }
            if (Get-NetTCPConnection -State Listen -LocalPort $listeners[0].LocalPort -ErrorAction SilentlyContinue) { throw 'Port still busy' }
        } finally {
            if (!$server.HasExited) { $server.Kill(); $server.WaitForExit() }
            $server.Dispose()
        }
    }
    $root = Join-Path $dir.FullName 'PrivacyGate'
    if (!(Get-Acl $root).AreAccessRulesProtected -or (Test-Path "$root/.private/access-token")) { throw 'Unexpected profile protection' }
    'PASS: checksum, portable WebView2, busy port, loopback, embedded UI, authorization, offline Mock, persisted chat, ACL, shutdown'
    if ($failed) { throw 'Open controls incomplete' }
} finally {
    $busy.Stop()
    for ($i=0; $i -lt 20; $i++) {
        try { Remove-Item -LiteralPath $dir.FullName -Recurse -Force; break }
        catch [System.IO.IOException] { if ($i -eq 19) { throw }; Start-Sleep -Milliseconds 250 }
    }
}
