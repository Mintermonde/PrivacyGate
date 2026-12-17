param([ValidateSet("mock","ollama")][string]$Provider="mock")
$ErrorActionPreference="Stop"
Set-Location "$PSScriptRoot/.."
$dir=New-Item -ItemType Directory -Path ".private/run-$([guid]::NewGuid())"
$env:PRIVACYGATE_DB=(Resolve-Path .private/uchebnye-dannye/company.sqlite).Path
$env:PRIVACYGATE_TOKEN=[guid]::NewGuid().ToString("N")
$env:PRIVACYGATE_DESKTOP="0"
$env:PRIVACYGATE_PORT=if($Provider -eq "mock"){"18787"}else{"18788"}
$api="http://127.0.0.1:$env:PRIVACYGATE_PORT/api"
$env:CLOUD_PROVIDER=$Provider
$env:CLOUD_API_KEY=$null
$env:CLOUD_ALLOW_CUSTOM_ENDPOINT="false"
$env:CLOUD_MAX_RETRIES="0"
$env:CLOUD_TIMEOUT_SECONDS="60"
$env:CLOUD_MODEL=if($Provider -eq "mock"){"mock-v1"}else{"qwen3:8b"}
$env:CLOUD_BASE_URL=if($Provider -eq "ollama"){"http://127.0.0.1:11434/v1"}
$server=Start-Process -FilePath (Resolve-Path target/debug/privacygate.exe).Path -WorkingDirectory $dir.FullName -PassThru -NoNewWindow -RedirectStandardError "$dir/stderr" -RedirectStandardOutput "$dir/stdout"
try {
    $headers=@{Authorization="Bearer $env:PRIVACYGATE_TOKEN"}
    for($i=0;$i -lt 30;$i++){
        if($server.HasExited){throw "Local API startup failed"}
        try {
            $health=Invoke-RestMethod "$api/health" -Headers $headers
            break
        } catch { Start-Sleep -Milliseconds 200 }
    }
    if($health.provider -ne $Provider -or $health.model -ne $env:CLOUD_MODEL){throw "Unexpected provider"}
    $mode=if($Provider -eq "mock"){"--mock"}else{"--strict"}
    node --no-warnings scripts/argus.mjs --api $mode
    $code=$LASTEXITCODE
    $headers["X-Provider-Revision"]=$health.revision
    $report=Invoke-RestMethod "$api/benchmark/run" -Method Post -Headers $headers
    $report | Select-Object total,passed,failed,attempts,responses,validated,failures,leaks,audit_completeness,fallbacks
    $calls=if($Provider -eq "mock"){0}else{12}
    if($report.total -ne 6 -or $report.passed -ne 6 -or $report.attempts -ne $calls -or $report.responses -ne $calls -or $report.validated -ne 12 -or $report.failures -ne 0 -or $report.fallbacks -ne 0 -or ($calls -and ($report.audit_completeness -ne 1 -or $report.leaks -ne 0))){throw "Benchmark failed"}
    exit $code
} finally {
    if(!$server.HasExited){$server.Kill()}
}
