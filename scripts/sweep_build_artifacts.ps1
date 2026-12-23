<#
.SYNOPSIS
    Automated Build Artifact Sweeper for Developer Workspaces.
.DESCRIPTION
    Scans project folders for bulky intermediate compiler artifacts (Rust target, .NET bin/obj,
    Unity Temp/Logs, Node caches) and cleans them to reclaim disk space.
#>

param(
    [string]$RootPath = "C:\Users\Widlily\Documents\projects",
    [int]$DaysOld = 3,
    [switch]$Force
)

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Write-Host "=== Sweeping Build Artifacts in: $RootPath ===" -ForegroundColor Cyan
Write-Host "Cleaning intermediate build artifacts older than $DaysOld days..."

$freedBytes = 0
$targetFolders = @("target", "bin", "obj", ".turbo", ".next\cache", ".parcel-cache", "__pycache__")

Get-ChildItem -Path $RootPath -Directory | ForEach-Object {
    $project = $_
    foreach ($tf in $targetFolders) {
        $found = Get-ChildItem -Path $project.FullName -Directory -Recurse -Depth 4 -Filter $tf -ErrorAction SilentlyContinue
        foreach ($dir in $found) {
            # Skip ctxcut if currently running
            if ($dir.FullName -match "ctxcut\\target") { continue }
            
            $lastMod = $dir.LastWriteTime
            if ($Force -or ($lastMod -lt (Get-Date).AddDays(-$DaysOld))) {
                $size = (Get-ChildItem -Path $dir.FullName -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
                if ($size -gt 10MB) {
                    $sizeMB = [math]::Round(($size / 1MB), 2)
                    Write-Host "  [-] Removing: $($dir.FullName) ($sizeMB MB)" -ForegroundColor Yellow
                    cmd.exe /c "rd /s /q `"$($dir.FullName)`""
                    $freedBytes += $size
                }
            }
        }
    }
}

$freedGB = [math]::Round(($freedBytes / 1GB), 2)
Write-Host "`n[SUCCESS] Build sweep complete! Total space freed: $freedGB GB" -ForegroundColor Green
