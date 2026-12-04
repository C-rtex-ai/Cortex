param([int] $Cdp = 9242, [int] $Runs = 6, [int] $HoldMs = 6000, [Parameter(Mandatory)] [string] $Folders)
# B-03: start a terminal-mode Claude Code agent in a folder Claude Code never trusted (its trust
# question shows), stop it, and record how the stop ended. One new project folder per run.
$Q = $PSScriptRoot
for ($i = 1; $i -le $Runs; $i++) {
  $dir = Join-Path $Folders ("trust-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
  New-Item -ItemType Directory -Force $dir | Out-Null
  $root = $dir.Replace('\', '\\')
  $js = "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const p=await inv('create_project',{request:{name:'Trust $i',root_path:'$root'}});const a=await inv('create_agent',{request:{display_name:'QA trust $i',project_id:p.project_id,runtime_id:'claude-code',config:{model:'haiku'},interaction:'terminal'}});window.__QA_ID=a.agent_id;const t=performance.now();const s=await inv('start_agent',{agentId:a.agent_id}).then(x=>x.state,e=>e.code);return {state:s,ms:Math.round(performance.now()-t)}})()"
  $start = node "$Q\cdp.mjs" $Cdp eval $js | ConvertFrom-Json
  Start-Sleep -Milliseconds $HoldMs
  $asked = node "$Q\cdp.mjs" $Cdp eval "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const t=await inv('agent_terminal',{agentId:window.__QA_ID});if(!t)return 'no terminal';const s=await inv('read_terminal',{agentId:window.__QA_ID,sessionId:t.session_id,after:null});const d=s.data;const text=typeof d==='string'?atob(d):String.fromCharCode(...d);return /trust/i.test(text.replace(/\[[0-9;?]*[A-Za-z]/g,'').replace(/\s+/g,''))})()"
  $stop = node "$Q\cdp.mjs" $Cdp eval "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const t=performance.now();const s=await inv('stop_agent',{agentId:window.__QA_ID}).then(a=>a.state,e=>e.code+': '+e.message);const a=(await inv('list_agents')).find(a=>a.agent_id===window.__QA_ID);const left=(await inv('list_processes')).length;return {stop:s,ms:Math.round(performance.now()-t),state:a.state,failure:a.last_failure&&a.last_failure.code,left}})()" | ConvertFrom-Json
  "run $i start=$($start.state) $($start.ms)ms trust_question=$asked | stop=$($stop.stop) $($stop.ms)ms state=$($stop.state) failure=$($stop.failure) tracked_left=$($stop.left)"
  node "$Q\cdp.mjs" $Cdp eval "window.__TAURI_INTERNALS__.invoke('remove_agent',{agentId:window.__QA_ID}).then(()=>'removed',e=>e.code)" | Out-Null
}
