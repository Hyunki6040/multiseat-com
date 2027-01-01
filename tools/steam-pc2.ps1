# Elevated, once: lets PC 2's user run their own Steam beside PC 1's.
# Steam allows one client per machine (Global\Valve_SteamIPC_Class), so PC 2 gets its own program folder and its own IPC name.
# C:\Steam-PC2 is a copy of the Steam folder without steamapps, userdata, config, logs and dumps.
# -Undo only gives the shared Steam icons back to the normal Steam; do that before `multiseat-com remove`.
param([string]$User, [string]$Dir = 'C:\Steam-PC2', [switch]$Undo)
$ErrorActionPreference = 'Stop'
$shared = "$env:PUBLIC\Desktop\Steam.lnk", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Steam\Steam.lnk" | Where-Object { Test-Path $_ }
$shell = New-Object -ComObject WScript.Shell
if ($Undo) {
    foreach ($f in $shared) { $l = $shell.CreateShortcut($f); if ($l.Arguments -match '^steam "(.+)"$') { $l.TargetPath = $Matches[1]; $l.Arguments = ''; $l.Save(); "undone: $f" } }
    return
}
if (-not $User) { throw '-User is missing: the Windows account of PC 2' }
$exe = Join-Path $Dir 'steam.exe'
$opt = '-master_ipc_name_override multiseat-com_pc2'
if (-not (Test-Path $exe)) { throw "$exe not found" }
$sid = (New-Object Security.Principal.NTAccount $User).Translate([Security.Principal.SecurityIdentifier]).Value
$home2 = (Get-CimInstance Win32_UserProfile -Filter "SID='$sid'").LocalPath
if (-not $home2) { throw "$User has never signed in" }

$desktop = Join-Path $home2 'Desktop'
$key = "Registry::HKEY_USERS\$sid\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders"
if (Test-Path $key) {
    # OneDrive may have moved the desktop.
    $raw = (Get-Item $key).GetValue('Desktop', $null, 'DoNotExpandEnvironmentNames')
    if ($raw) { $desktop = $raw -replace '%USERPROFILE%', $home2 }
}
$link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $desktop 'Steam (PC 2).lnk'))
$link.TargetPath = $exe
$link.Arguments = $opt
$link.WorkingDirectory = $Dir
$link.Save()
"shortcut: $($link.FullName)"

# Everybody sees these two. Behind them multiseat-com picks the right Steam; in PC 2 the normal one would fight with the copy.
$seat = Join-Path $env:ProgramFiles 'multiseat-com\multiseat-com.exe'
foreach ($f in $shared) {
    $l = $shell.CreateShortcut($f)
    if ($l.TargetPath -notlike '*\steam.exe') { "already done: $f"; continue }
    $normal = $l.TargetPath
    $l.IconLocation = "$normal,0"; $l.TargetPath = $seat; $l.Arguments = "steam `"$normal`""; $l.WorkingDirectory = Split-Path $normal
    $l.Save()
    "shared shortcut: $f"
}

if (Test-Path "Registry::HKEY_USERS\$sid") {
    # steam:// links and Steam's own autostart must open this copy too, or they would start PC 1's.
    $open = "Registry::HKEY_USERS\${sid}_Classes\steam\Shell\Open\Command"
    New-Item $open -Force | Out-Null
    Set-Item $open "`"$exe`" $opt -- `"%1`""
    Set-ItemProperty "Registry::HKEY_USERS\${sid}_Classes\steam" 'URL Protocol' ''
    $run = "Registry::HKEY_USERS\$sid\Software\Microsoft\Windows\CurrentVersion\Run"
    if ((Get-Item $run -EA SilentlyContinue).Property -contains 'Steam') { Set-ItemProperty $run Steam "`"$exe`" $opt -silent" }
    'links and autostart: done'
} else { Write-Warning "$User is not signed in: steam:// links still open the normal Steam. Run this again while PC 2 is on." }
