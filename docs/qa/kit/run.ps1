param(
  [Parameter(Mandatory)] [string] $Exe,
  [Parameter(Mandatory)] [string] $Root,
  [int] $Cdp = 9241,
  [int] $Mcp = 47941,
  [switch] $Activate,
  [switch] $Fresh
)
# Launches an isolated Cortex and waits for the UI. Prints JSON: pid, timings.
$ErrorActionPreference = 'Stop'
$data = Join-Path $Root 'local\Cortex'
if ($Fresh -and (Test-Path $Root)) { throw "Root exists; pick a new one" }
New-Item -ItemType Directory -Force $data, (Join-Path $Root 'webview') | Out-Null
if ($Activate) {
  foreach ($f in 'beta_access.json', 'setup.json') {
    $src = Join-Path "$env:USERPROFILE\AppData\Local\Cortex" $f
    if ((Test-Path $src) -and -not (Test-Path (Join-Path $data $f))) { Copy-Item $src $data }
  }
}
$cfg = Join-Path $data 'config.json'
if ($Mcp -gt 0 -and -not (Test-Path $cfg)) { [IO.File]::WriteAllText($cfg, "{`"schema_version`": 1, `"mcp`": {`"port`": $Mcp}}") }
Get-ChildItem Env: | Where-Object { $_.Name -like 'CLAUDE*' -or $_.Name -like 'ANTHROPIC*' } | ForEach-Object { [Environment]::SetEnvironmentVariable($_.Name, $null, 'Process') }
$env:LOCALAPPDATA = Join-Path $Root 'local'
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Root 'webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$Cdp"
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -PassThru
$pageMs = $null; $uiMs = $null; $ui = $null
while ($sw.ElapsedMilliseconds -lt 60000) {
  try {
    $t = Invoke-RestMethod "http://127.0.0.1:$Cdp/json" -TimeoutSec 1
    if ($t | Where-Object type -eq 'page') { if (-not $pageMs) { $pageMs = $sw.ElapsedMilliseconds } }
  } catch {}
  if ($pageMs) {
    $ui = node (Join-Path $PSScriptRoot 'cdp.mjs') $Cdp eval "document.querySelector('nav[aria-label=Primary]') ? 'nav' : (document.body.innerText.trim().slice(0,120) || '')" 2>$null
    if ($ui -and $ui -ne '""') { $uiMs = $sw.ElapsedMilliseconds; break }
  }
  Start-Sleep -Milliseconds 250
}
$proc = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
[pscustomobject]@{ pid = $p.Id; page_ms = $pageMs; ui_ms = $uiMs; ui = $ui; ws_mb = if ($proc) { [math]::Round($proc.WorkingSet64 / 1MB) } else { $null }; data = $data } | ConvertTo-Json -Compress

