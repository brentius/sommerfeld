# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Packaged-app smoke test on Windows (spec sections 9.5, 9.8): install the
# real installer for the current user, check what it put where, use it, and
# uninstall it. Nothing may need administrator rights or touch HKLM.
#
# usage: windows.ps1 -Installer <setup.exe> -Product "Sommerfeld Nightly" -Binary SommerfeldNightly -Design <file.sfd>

param(
    [Parameter(Mandatory)] [string] $Installer,
    [Parameter(Mandatory)] [string] $Product,
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Design
)
$ErrorActionPreference = "Stop"
$failures = @()
function Check([bool] $ok, [string] $what) {
    if ($ok) { Write-Output "ok    $what" } else { Write-Output "FAIL  $what"; $script:failures += $what }
}

$dir = Join-Path $env:LOCALAPPDATA "Programs\$Product"
$exe = Join-Path $dir "$Binary.exe"
$uninstallKeys = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*"
$hklmKeys = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*", "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"

# Install, silently, for this user.
$t = Measure-Command { $p = Start-Process -FilePath $Installer -ArgumentList "/S" -Wait -PassThru }
Check ($p.ExitCode -eq 0) "silent install exits 0 ($([int]$t.TotalSeconds) s)"
Check (Test-Path $exe) "app installed in $dir"
foreach ($f in "sommerfeld-cli.exe", "nec2c.exe", "third-party-licenses\README.md", "LICENSES\GPL-3.0-or-later.txt") {
    Check (Test-Path (Join-Path $dir $f)) "bundled $f"
}
$entry = Get-ItemProperty $uninstallKeys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $Product }
Check ($null -ne $entry) "per-user uninstall entry (HKCU)"
$machine = Get-ItemProperty $hklmKeys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $Product }
Check ($null -eq $machine) "no machine-wide (HKLM) uninstall entry"
Check (Test-Path "HKCU:\Software\Classes\.sfd") ".sfd registered for this user"

# The bundled CLI and engine work.
$cli = Join-Path $dir "sommerfeld-cli.exe"
& $cli --version
Check ($LASTEXITCODE -eq 0) "sommerfeld-cli --version"
& $cli check $Design | Out-Null
Check ($LASTEXITCODE -eq 0) "sommerfeld-cli check"
& $cli solve $Design | Out-Null
Check ($LASTEXITCODE -eq 0) "sommerfeld-cli solve (bundled nec2c)"

# Startup: the installed app shows its first real frame (spec 9.5).
$py = (Get-Command python -ErrorAction SilentlyContinue).Source
& $py (Join-Path $PSScriptRoot "..\startup-probe.py") $exe $Design --runs 3
Check ($LASTEXITCODE -eq 0) "startup probe (no safety-fallback reveal)"

# Single instance: a second launch hands its file over and exits.
$env:SOMMERFELD_DISABLE_UPDATES = "1"
$first = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds 8
$t = Measure-Command { $second = Start-Process -FilePath $exe -ArgumentList "`"$Design`"" -Wait -PassThru }
Check ($second.ExitCode -eq 0) "second launch exits 0 after handing over ($([int]$t.TotalMilliseconds) ms)"
Check (-not $first.HasExited) "the first instance is still running"
Check (@(Get-Process -Name $Binary -ErrorAction SilentlyContinue).Count -eq 1) "exactly one app process"
Stop-Process -Id $first.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2

# Uninstall cleanly.
$uninstaller = Join-Path $dir "uninstall.exe"
$p = Start-Process -FilePath $uninstaller -ArgumentList "/S" -Wait -PassThru
Start-Sleep -Seconds 3  # the NSIS uninstaller finishes from a copy of itself
Check ($p.ExitCode -eq 0) "silent uninstall exits 0"
Check (-not (Test-Path $exe)) "app removed"
$entry = Get-ItemProperty $uninstallKeys -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $Product }
Check ($null -eq $entry) "uninstall entry removed"

if ($failures.Count) { Write-Output "`n$($failures.Count) check(s) failed"; exit 1 }
Write-Output "`nall checks passed"
