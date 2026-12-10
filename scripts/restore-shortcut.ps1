$ErrorActionPreference = "Stop"

$backupDir = Join-Path $env:LOCALAPPDATA "agy-splash\shortcut-backups"
$targets = @(
    @{ Name = "Taskbar"; Path = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Antigravity.lnk" },
    @{ Name = "StartMenu"; Path = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Antigravity.lnk" },
    @{ Name = "Desktop"; Path = "$env:USERPROFILE\Desktop\Antigravity.lnk" }
)

$restored = 0
foreach ($t in $targets) {
    $bak = Join-Path $backupDir ("Antigravity_" + $t.Name + ".lnk.bak")
    if (Test-Path $bak) {
        Copy-Item -Path $bak -Destination $t.Path -Force
        Write-Host "[Restored] $($t.Name): $($t.Path)"
        $restored++
    } else {
        Write-Host "[Skip] No backup found for $($t.Name)"
    }
}

if ($restored -eq 0) {
    Write-Warning "No backup files were found in $backupDir."
} else {
    Write-Host "`nRestored $restored original Antigravity shortcut(s)."
}
