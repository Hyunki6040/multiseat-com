---
title: "Two people, one PC: how to use one computer for two users at once"
description: How two users can share one Windows PC at the same time with two monitors, two keyboards and two mice. What you need, the steps, and Steam for both.
lang: en
topic: two-people
---

# Two people, one PC: how to use one computer for two users at once

*Last updated: 2 January 2027, version 0.3.0*

Two people can use one Windows PC at the same time if each has a monitor, a keyboard and a mouse, and multiseat software gives each of them a desktop. With the free program multiseatcom the second person signs in to their own Windows account on the second monitor, while you keep working on the first.

## What do I need?

- A 64-bit Windows 11 PC
- Two monitors on the same PC
- Two keyboards and two mice. The second person's must be USB, by cable or USB receiver, not Bluetooth
- A second Windows account with a password

You do not need a second graphics card, a virtual machine or a second Windows installation.

## How do I split one PC into two?

1. Create the second account in Windows under **Settings → Accounts → Other users**, and sign in to it once.
2. Download and run [multiseatcom](https://github.com/Hyunki6040/multiseat-com/releases/latest).
3. Press **Set PC 2 account** and enter that account and its password.
4. Press **Install service** and confirm the administrator prompt.
5. Choose **Two people**. Drag one monitor, one keyboard and one mouse to PC 2.
6. Switch to **On** and press **Apply**.

Not sure which keyboard is which? Press a key. Its card lights up.

![The multiseatcom window with devices divided between PC 1 and PC 2](images/light.png)

## Two Steam accounts on one PC

Steam runs only once per PC, so PC 2 needs a copy of it.

1. Copy Steam's folder to `C:\Steam-PC2`, without `steamapps`, `userdata`, `config`, `logs` and `dumps`.
2. Get [`tools/steam-pc2.ps1`](https://github.com/Hyunki6040/multiseat-com/blob/main/tools/steam-pc2.ps1) and run it in an administrator PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File steam-pc2.ps1 -User "account of PC 2"
```

The normal Steam icon then opens the right Steam for each person. Each person needs their own Steam account. Before you remove multiseatcom, run the script once with `-Undo`.

## Will games run well?

We have not measured it. Both people share one processor and one graphics card, and PC 2's picture goes through Windows' Remote Desktop control. Games with anti-cheat are untested and may refuse to run. Office work, homework and the web are the safe choice for PC 2.

## An app does not open on PC 2

The app is probably still open in another sign-in of the same account. Press **Sign out leftovers** in the multiseatcom window on PC 2.

## Three typical homes for it

- **The family PC.** One does homework, one plays, nobody files a complaint with the parents.
- **The small office.** One strong PC, two desks, until the second PC is approved by someone who is on holiday.
- **The workshop or front desk.** One person serves customers, the other does the books, on the same machine.

[Back to the project](https://github.com/Hyunki6040/multiseat-com) · [Compared with ASTER](aster-alternative.md) · [How it works](how-it-works.md)
