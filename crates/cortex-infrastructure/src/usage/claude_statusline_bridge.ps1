# Cortex Usage Monitor: bridge for the status line of Claude Code.
#
# Claude Code runs this script after each message of an interactive session and
# hands it a JSON document on stdin. The script keeps ONLY the plan limits of it
# (rate_limits: the 5-hour and the weekly window) and writes them, with the
# time, beside the script, where Cortex reads them. It never writes anything
# else, never reaches the network and prints nothing, so the status line of
# Claude Code stays empty.
try {
    $raw = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($raw)) { exit 0 }
    $limits = ($raw | ConvertFrom-Json).rate_limits
    if ($null -eq $limits) { exit 0 }
    $snapshot = [ordered]@{
        observed_at = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        rate_limits = $limits
    }
    $target = Join-Path $PSScriptRoot 'claude-statusline.json'
    $temporary = "$target.tmp"
    $json = $snapshot | ConvertTo-Json -Depth 6 -Compress
    [IO.File]::WriteAllText($temporary, $json, (New-Object Text.UTF8Encoding $false))
    Move-Item -LiteralPath $temporary -Destination $target -Force
} catch {
}
exit 0
