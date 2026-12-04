# Cortex Usage Monitor: bridge for the status line of Claude Code.
#
# Claude Code runs this script after each message of an interactive session and
# hands it a JSON document on stdin. The script keeps ONLY the plan limits of it
# (rate_limits: the 5-hour and the weekly window) and writes them, with the
# time, beside the script, where Cortex reads them. It never reaches the
# network. It preserves the previous status line command or renders context
# and quota usage when there was no previous command.
try {
    $raw = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($raw)) { exit 0 }
    $state = $raw | ConvertFrom-Json
    $limits = $state.rate_limits
    # Claude Code sends no rate_limits before the first answer of a session:
    # the last snapshot then stays, instead of an empty one replacing it.
    if ($null -ne $limits -and @($limits.PSObject.Properties).Count -gt 0) {
        $snapshot = [ordered]@{
            observed_at = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
            rate_limits = $limits
        }
        $target = Join-Path $PSScriptRoot 'claude-statusline.json'
        $temporary = "$target.tmp"
        $json = $snapshot | ConvertTo-Json -Depth 6 -Compress
        [IO.File]::WriteAllText($temporary, $json, (New-Object Text.UTF8Encoding $false))
        Move-Item -LiteralPath $temporary -Destination $target -Force
    }
    $originalFile = Join-Path $PSScriptRoot 'claude-statusline-original.json'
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
        foreach ($window in @(
            [pscustomobject]@{ label = '5h'; value = $limits.five_hour },
            [pscustomobject]@{ label = '7d'; value = $limits.seven_day }
        )) {
            if ($null -ne $window.value.used_percentage) {
                $parts += "$($window.label) $([math]::Round([double]$window.value.used_percentage))% used"
            }
        }
        if ($parts.Count -gt 0) { [Console]::Out.WriteLine(($parts -join ' | ')) }
    }
} catch {
}
exit 0
