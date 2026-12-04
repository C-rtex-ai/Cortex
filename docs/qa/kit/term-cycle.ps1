param([int] $Cdp = 9242, [int] $Runs = 3, [string] $Mode = 'terminal', [int] $HoldMs = 8000)
# Start/stop a claude-code agent N times; record pid tree while READY and stop outcome.
$Q = $PSScriptRoot
$pid0 = node "$Q\cdp.mjs" $Cdp eval "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const p=(await inv('list_projects')).find(p=>p.name==='QA');const a=await inv('create_agent',{request:{display_name:'QA cycle',project_id:p.project_id,runtime_id:'claude-code',config:{model:'haiku'},interaction:'$Mode'}});window.__QA_ID=a.agent_id;return a.agent_id})()"
for ($i = 1; $i -le $Runs; $i++) {
  $start = node "$Q\cdp.mjs" $Cdp eval "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const t=performance.now();const s=await inv('start_agent',{agentId:window.__QA_ID}).then(a=>a.state,e=>e.code);const ps=await inv('list_processes');return {state:s,ms:Math.round(performance.now()-t),pids:ps.map(p=>p.pid)}})()" | ConvertFrom-Json
  Start-Sleep -Milliseconds $HoldMs
  $tree = foreach ($rp in $start.pids) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
    $set = @([int]$rp); $grew = $true
    while ($grew) { $grew = $false; foreach ($p in $all) { if ($set -contains [int]$p.ParentProcessId -and $set -notcontains [int]$p.ProcessId) { $set += [int]$p.ProcessId; $grew = $true } } }
    $me = $all | Where-Object { [int]$_.ProcessId -eq [int]$rp }
    "root=$($me.Name)#$rp parent=$($me.ParentProcessId) tree=" + (($all | Where-Object { $set -contains [int]$_.ProcessId } | ForEach-Object { "$($_.Name)#$($_.ProcessId)" }) -join ',')
  }
  $stop = node "$Q\cdp.mjs" $Cdp eval "(async()=>{const inv=window.__TAURI_INTERNALS__.invoke;const t=performance.now();const s=await inv('stop_agent',{agentId:window.__QA_ID}).then(a=>a.state,e=>e.code+': '+e.message);const ps=await inv('list_processes');const a=(await inv('list_agents')).find(a=>a.agent_id===window.__QA_ID);return {stop:s,ms:Math.round(performance.now()-t),left:ps.length,state:a.state,failure:a.last_failure&&a.last_failure.code}})()" | ConvertFrom-Json
  $alive = @($start.pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
  "run $i start=$($start.state) $($start.ms)ms | $tree | stop=$($stop.stop) $($stop.ms)ms state=$($stop.state) failure=$($stop.failure) tracked_left=$($stop.left) os_alive=$($alive -join ',')"
  if ($stop.state -ne 'STOPPED') { node "$Q\cdp.mjs" $Cdp eval "window.__TAURI_INTERNALS__.invoke('stop_agent',{agentId:window.__QA_ID}).then(a=>a.state,e=>e.code)" | Out-Null }
}
node "$Q\cdp.mjs" $Cdp eval "window.__TAURI_INTERNALS__.invoke('remove_agent',{agentId:window.__QA_ID}).then(()=>'removed',e=>e.code)"
