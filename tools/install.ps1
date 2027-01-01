# Installs dist\multiseat-com.exe and PC 2's Steam entry with a single UAC prompt. The result is in %TEMP%\multiseat-com-install.log.
# $Owner = the account that may publish updates (package.cmd). Later versions install themselves, without this script.
param([string]$Owner = $env:USERNAME, [Parameter(Mandatory)][string]$Pc2, [switch]$Elevated, [string]$Log = "$env:TEMP\multiseat-com-install.log")
if (-not $Elevated) {
    Remove-Item $Log -ErrorAction SilentlyContinue
    try { $p = Start-Process powershell -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ErrorAction Stop -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Elevated -Owner `"$Owner`" -Pc2 `"$Pc2`" -Log `"$Log`"" }
    catch { "not installed: $_"; exit 1 }
    Get-Content $Log -Encoding utf8
    # Here and not above: the control window must not run elevated.
    if ($p.ExitCode -eq 0) { Start-Process "$env:ProgramFiles\multiseat-com\multiseat-com.exe" -ArgumentList logon }
    exit $p.ExitCode
}
$exe = Join-Path (Split-Path $PSScriptRoot) 'dist\multiseat-com.exe'
$err = "$Log.err"
$p = Start-Process $exe -ArgumentList "setup `"$Owner`" `"$Pc2`"" -Wait -PassThru -WindowStyle Hidden -RedirectStandardError $err
"setup: exit $($p.ExitCode)" | Out-File $Log -Encoding utf8
Get-Content $err -Encoding utf8 | Out-File $Log -Append -Encoding utf8
Remove-Item $err -ErrorAction SilentlyContinue
try { & "$PSScriptRoot\steam-pc2.ps1" -User $Pc2 *>&1 | Out-File $Log -Append -Encoding utf8 } catch { "steam: $_" | Out-File $Log -Append -Encoding utf8 }
exit $p.ExitCode
