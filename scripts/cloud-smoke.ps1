param([Parameter(Mandatory)][string]$Provider,[Parameter(Mandatory)][string]$Model,[switch]$AllowPaid)
$ErrorActionPreference="Stop"
if(!$AllowPaid -or !$env:PRIVACYGATE_TOKEN){throw "Requires explicit -AllowPaid and a local session"}
$api="http://127.0.0.1:8787/api/providers"
$headers=@{Authorization="Bearer $env:PRIVACYGATE_TOKEN"}
$state=Invoke-RestMethod $api -Headers $headers -MaximumRedirection 0
$active=$state.active
$profile=$state.registry | Where-Object { $_.id -ceq $Provider -and $_.requires_api_key }
if(!$profile -or !$active.revision -or $active.provider -cne $Provider -or $active.model -cne $Model -or $active.retries -ne 0){throw "Select the requested cloud provider and model with retries=0 first"}
$headers["X-Provider-Revision"]=$active.revision
$test=Invoke-RestMethod "$api/test" -Headers $headers -Method Post -MaximumRedirection 0
if(!$test.ok -or $test.provider -cne $Provider -or $test.model -cne $Model){throw "Cloud smoke test failed"}
$test | Select-Object ok,latency_ms,prompt_tokens,completion_tokens
