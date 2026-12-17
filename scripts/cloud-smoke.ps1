param([Parameter(Mandatory)][string]$Provider,[Parameter(Mandatory)][string]$Model,[switch]$AllowPaid)
$ErrorActionPreference="Stop"
if(!$AllowPaid -or !$env:PRIVACYGATE_TOKEN){throw "Requires explicit -AllowPaid and a local session"}
$port=if($env:PRIVACYGATE_PORT){[uint16]$env:PRIVACYGATE_PORT}else{8787}
$api="http://127.0.0.1:$port/api/providers"
$headers=@{Authorization="Bearer $env:PRIVACYGATE_TOKEN"}
$state=Invoke-RestMethod $api -Headers $headers -MaximumRedirection 0
$active=$state.active
$profile=$state.registry | Where-Object { $_.id -ceq $Provider -and $_.requires_api_key }
if(!$profile -or !$active.revision -or $active.provider -cne $Provider -or $active.model -cne $Model -or $active.retries -ne 0){throw "Select the requested cloud provider and model with retries=0 first"}
$headers["X-Provider-Revision"]=$active.revision
if($Provider -ceq "polza"){
    if($Model -cne "google/gemini-3.1-flash-lite" -or $active.base_url -cne "https://polza.ai/api/v1"){throw "Unexpected Polza profile"}
    $models=Invoke-RestMethod "$api/models" -Headers $headers -MaximumRedirection 0
    if($models.models -cnotcontains $Model){throw "Missing model in public catalog"}
}
$audit="http://127.0.0.1:$port/api/audit"
$before=Invoke-RestMethod $audit -Headers $headers -MaximumRedirection 0
$test=Invoke-RestMethod "$api/test" -Headers $headers -Method Post -MaximumRedirection 0
if(!$test.ok -or $test.provider -cne $Provider -or $test.model -cne $Model){throw "Cloud smoke test failed"}
$after=Invoke-RestMethod $audit -Headers $headers -MaximumRedirection 0
$pair=@($after | Select-Object -Skip $before.Count)
if($pair.Count -ne 2 -or $pair[0].audit_id -ne $pair[1].audit_id -or $pair[0].provider -cne $Provider -or $pair[0].delivery_status -ne "attempted" -or $pair[1].delivery_status -ne "received" -or $pair[1].http_status -ne 200 -or $pair[0].request_body.model -cne $Model){throw "Unexpected audit; check billing before any further calls"}
$test | Select-Object ok,latency_ms,prompt_tokens,completion_tokens,cost_rub
if($Provider -ceq "polza" -and $null -eq $test.cost_rub){throw "Unknown cost; check billing before any further calls"}
