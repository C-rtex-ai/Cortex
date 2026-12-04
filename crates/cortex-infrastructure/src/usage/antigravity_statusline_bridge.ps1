# Cortex Usage Monitor: Antigravity's documented statusLine JSON bridge.
try {
    $raw = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($raw)) { exit 0 }
    $state = $raw | ConvertFrom-Json
    $now = [DateTimeOffset]::UtcNow
    $windows = @()
    $amounts = @()
    $statusParts = @()
    if ($null -ne $state.quota) {
        foreach ($bucket in $state.quota.PSObject.Properties) {
            $name = $bucket.Name.ToLowerInvariant()
            $reset = $null
            if ($bucket.Value.reset_time) {
                try { $reset = ([DateTimeOffset]::Parse($bucket.Value.reset_time)).ToUnixTimeSeconds() } catch { }
            }
            # An untouched bucket comes with the epoch (1970) and 0 seconds: no reset time.
            if ($reset -le 0 -and $bucket.Value.reset_in_seconds -is [ValueType] -and $bucket.Value.reset_in_seconds -gt 0) {
                $reset = $now.ToUnixTimeSeconds() + [long]$bucket.Value.reset_in_seconds
            }
            if ($reset -le 0) { $reset = $null }
            if ($bucket.Value.disabled -eq $true) { continue }
            if ($null -ne $bucket.Value.remaining_fraction) {
                $fraction = [double]$bucket.Value.remaining_fraction
                if ($fraction -lt 0 -or $fraction -gt 1) { continue }
                $minutes = if ($name -match 'five.?hour|5h') { 300 } elseif ($name -match 'week|7d') { 10080 } elseif ($name -match 'month|30d') { 43200 } elseif ($name -match 'day|24h') { 1440 } else { $null }
                $windows += [ordered]@{ label = $bucket.Name; used_percentage = (1 - $fraction) * 100; duration_minutes = $minutes; resets_at = $reset }
                $statusParts += "$($bucket.Name) $([math]::Round($fraction * 100))% left"
            } elseif ($null -ne $bucket.Value.remaining_amount) {
                try {
                    $remaining = [double]$bucket.Value.remaining_amount
                    if (-not [double]::IsNaN($remaining) -and -not [double]::IsInfinity($remaining) -and $remaining -ge 0) {
                        $amounts += [ordered]@{ label = $bucket.Name; remaining = $remaining; resets_at = $reset }
                        $statusParts += "$($bucket.Name) $remaining left"
                    }
                } catch { }
            }
        }
    }
    # A status update without quota keeps the last snapshot instead of emptying it.
    if ($windows.Count -gt 0 -or $amounts.Count -gt 0) {
        $snapshot = [ordered]@{ observed_at = $now.ToUnixTimeSeconds(); plan_tier = $state.plan_tier; windows = @($windows); amounts = @($amounts) }
        $target = Join-Path $PSScriptRoot 'antigravity-statusline.json'
        $temporary = "$target.tmp"
        $json = $snapshot | ConvertTo-Json -Depth 6 -Compress
        [IO.File]::WriteAllText($temporary, $json, (New-Object Text.UTF8Encoding $false))
        Move-Item -LiteralPath $temporary -Destination $target -Force
    }
    $originalFile = Join-Path $PSScriptRoot 'antigravity-statusline-original.json'
    $rendered = $false
    if (Test-Path -LiteralPath $originalFile) {
        $originalCommand = (Get-Content -LiteralPath $originalFile -Raw | ConvertFrom-Json).command
        if ($originalCommand) {
            $start = New-Object Diagnostics.ProcessStartInfo
            $start.FileName = $env:ComSpec
            $start.Arguments = "/d /s /c `"$originalCommand`""
            $start.UseShellExecute = $false
            $start.CreateNoWindow = $true
            $start.RedirectStandardInput = $true
            $start.RedirectStandardOutput = $true
            $process = [Diagnostics.Process]::Start($start)
            $process.StandardInput.Write($raw)
            $process.StandardInput.Close()
            $display = $process.StandardOutput.ReadToEnd()
            if ($process.WaitForExit(4000)) { [Console]::Out.Write($display); $rendered = $true } else { $process.Kill() }
        }
    }
    if (-not $rendered) {
        $parts = @()
        if ($state.model.display_name) { $parts += $state.model.display_name }
        if ($null -ne $state.context_window.used_percentage) {
            $parts += "Context $([math]::Round([double]$state.context_window.used_percentage))%"
        }
        $parts += $statusParts
        if ($parts.Count -gt 0) { [Console]::Out.WriteLine(($parts -join ' | ')) }
    }
} catch {
}
exit 0
