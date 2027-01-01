---
title: How multiseatcom works
description: How one Windows PC serves two people with child sessions, WinUSB and the Remote Desktop control, and what multiseatcom changes on your PC.
---

# How multiseatcom works

*Last updated: 2 January 2027, version 0.3.0*

multiseatcom runs the second person's desktop as a Windows child session, shows it full screen on the second monitor, and sends that person's keyboard and mouse there. PC 1 stays the normal Windows desktop.

## The parts

| Part | How |
|---|---|
| Second desktop | A [child session](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions), part of Windows since Windows 8, signed in with the second person's account |
| Picture | The Remote Desktop control that comes with Windows, in a full-screen window on the second monitor |
| Keyboard and mouse | The second person's USB devices are switched to WinUSB, a driver that comes with Windows, so that PC 1 no longer sees them. multiseatcom reads them and replays the input in PC 2 |
| Sound | Both people can share one speaker. For separate speakers, sides or volumes, all sound goes to a silent virtual speaker first, and each person's share is copied to their real one |
| Pointer and windows | Windows still counts PC 2's monitor as part of PC 1's desktop, so PC 1's pointer and windows are fenced off from it |

## What does it change on my PC?

| While two people use it, undone when the service stops | Until you remove it |
|---|---|
| The second person's keyboard and mouse use WinUSB | The Windows service `multiseat-com` |
| The place of the second monitor | The folder `C:\Program Files\multiseat-com`, a Start menu entry and a start at sign-in |
| The default speaker, if sound is separated | Child sessions are enabled |

Settings are in `C:\ProgramData\multiseat-com`. PC 2's password is kept in the Windows Credential Manager of your account. Removing the program leaves both, so delete them yourself if you want them gone.

## What if something breaks?

Press `Ctrl+Alt+Shift+F12`. It switches two-person mode off and gives every device back to PC 1. Stopping the service does the same.

## Is it safe?

The service runs as SYSTEM, because switching drivers needs that. It runs only the installed exe, from a folder that normal users cannot write to. Updates are taken from a folder that only administrators and the account that installed the program can write to. The code is open: [read it](https://github.com/Hyunki6040/multiseat-com/tree/main/src). Problems go to the [security policy](https://github.com/Hyunki6040/multiseat-com/blob/main/SECURITY.md).
