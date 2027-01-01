<p align="center"><img src="docs/images/banner.png" alt="multiseatcom: free, open source ASTER alternative, one Windows PC for two people" width="800"></p>

<h1 align="center">multiseatcom</h1>

<p align="center"><b>One Windows PC, two people, two desktops. The free, open source ASTER alternative.</b></p>

<p align="center">
  <a href="https://github.com/Hyunki6040/multiseat-com/releases/latest"><img src="https://img.shields.io/github/v/release/Hyunki6040/multiseat-com" alt="Latest release"></a>
  <a href="https://github.com/Hyunki6040/multiseat-com/actions/workflows/ci.yml"><img src="https://github.com/Hyunki6040/multiseat-com/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <a href="https://github.com/Hyunki6040/multiseat-com/stargazers"><img src="https://img.shields.io/github/stars/Hyunki6040/multiseat-com?style=flat" alt="GitHub stars"></a>
</p>

<p align="center"><a href="https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe"><b>Download</b></a> · <a href="#install">Install</a> · <a href="#what-it-cannot-do">Limits</a> · <a href="#faq">FAQ</a> · <a href="ROADMAP.md">Roadmap</a></p>

<p align="center">English · <a href="README.ko.md">한국어</a> · <a href="README.ja.md">日本語</a> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

multiseatcom is free, open source multiseat software that lets two people use one Windows PC at the same time. Plug in a second monitor, keyboard and mouse, and the second person gets their own desktop, signed in to their own Windows account. It is an alternative to the commercial program ASTER for two seats, under the MIT license.

And no, it is not a website. We spent the `.com` money on a second mouse.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dark.png">
  <img src="docs/images/light.png" alt="The multiseatcom window: monitors, keyboards, mice and speakers divided between PC 1 and PC 2" width="760">
</picture>

## Does this sound like you?

- **Your little brother said "one more game".** That was three hours ago. Give him his own seat and call it diplomacy.
- **The new hire starts today, the new PC arrives next month.** You have one tower and two monitors. Welcome aboard, mind the cables.
- **Somebody "just quickly checked something" on your PC.** Your 47 tabs are gone. Separate accounts, separate tabs, same marriage.
- **You read e-mail on 16 cores.** Half of them will not notice if somebody else moves in.

## What you get

Everything in this table is free, and stays free.

| Feature | What it does |
|---|---|
| Clone, Extend, Two people | Switch what the two monitors do with one button |
| Drag and drop | Move a monitor, keyboard or mouse card to the other side to hand it over |
| A speaker per person | Or split one stereo speaker: left for you, right for them |
| A volume per person | 0 is mute. We do not ask whose |
| Clipboard sharing, on or off | Off means nobody sees what the other one copies |
| Three profiles and an undo | Workday, weekend, truce |
| Emergency recovery | `Ctrl+Alt+Shift+F12` gives every device back to PC 1 |
| Updates that roll back | If a new version does not stay up, the old one returns |
| Five languages | English, 한국어, 日本語, Русский, Español. The window follows the language of Windows |
| Keep awake, notifications, diagnostics, tray icon, dark mode | The boring things you would miss |

<details>
<summary>Settings page</summary>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings_dark.png">
  <img src="docs/images/settings_light.png" alt="Settings of multiseatcom: volume per person, clipboard, profiles and emergency recovery" width="760">
</picture>
</details>

## Install

**You need:** 64-bit Windows 11, two monitors, two keyboards and mice (the second person's by USB), and a second Windows account with a password. A PIN alone does not work.

1. Download [multiseat-com.exe](https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe) and run it. It is not code-signed yet, so SmartScreen may warn you. You can also [build it yourself](CONTRIBUTING.md#build).
2. Press **Set PC 2 account** and enter the second person's Windows account and password.
3. Press **Install service**. Windows asks for administrator rights once.
4. Choose **Two people** and drag the second person's devices to PC 2.
5. Switch the button at the top right to **On** and press **Apply**.

To update, quit the window from the tray icon, run the new version and press **Reinstall**. To remove it, run this in an administrator PowerShell:

```powershell
& "$env:ProgramFiles\multiseat-com\multiseat-com.exe" remove
```

## How it works

PC 2 is a Windows [child session](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions), a second desktop session that Microsoft documents and ships with Windows. No Windows file is changed, and no driver of our own is installed.

```mermaid
flowchart LR
  K[Second keyboard and mouse] -->|WinUSB, a Windows driver| S[multiseatcom]
  S -->|input| C[PC 2: child session, own account]
  C -->|picture, through Windows' own Remote Desktop control| M[Second monitor]
  C -->|sound| A[PC 2's speaker]
  Y[Your keyboard and mouse] --> P[PC 1: your normal desktop] --> N[Your monitor]
```

More detail, including what it changes on your PC: [How it works](docs/how-it-works.md).

## multiseatcom or ASTER?

| | multiseatcom | ASTER |
|---|---|---|
| Price | Free | Paid, two-week trial |
| Source code | Open, MIT | Not offered on its website |
| People per PC | 2 | Up to 12 |
| Windows | 11 (64-bit) | 7, 8, 10, 11, Server 2016 to 2022 |

ASTER's column is from [ibiksoft.com](https://ibiksoft.com/), read on 2 January 2027. If you need three or more seats, buy ASTER. We mean it. The longer version: [ASTER alternatives compared](docs/aster-alternative.md).

## What it cannot do

Read this before installing. It saves us both an issue.

- **Two people, not three.** Windows allows one active child session at a time.
- **No Bluetooth keyboard or mouse on PC 2.** Use a cable or a USB receiver.
- **Game performance is not measured yet.** PC 2's picture goes through Windows' Remote Desktop control. Games with anti-cheat are untested and may refuse to run.
- **Steam runs once per PC.** PC 2 needs [its own copy](docs/two-people-one-pc.md#two-steam-accounts-on-one-pc).
- **Separate speakers or volumes need the virtual device "Steam Streaming Speakers"**, which comes with Steam.
- **PC 2 ends when PC 1 signs out.** Yes, this is how older siblings stay in power.
- It was built and used on one PC with Windows 11 Pro. Windows 11 Home and Windows 10 are untested. [Tell us](https://github.com/Hyunki6040/multiseat-com/issues/new/choose) if it works on yours.

## FAQ

### Can two people use one PC at the same time?

Yes. Connect a second monitor, keyboard and mouse and run multiseat software such as multiseatcom. Each person signs in to their own Windows account and works on their own desktop at the same time. Step by step: [Two people, one PC](docs/two-people-one-pc.md).

### Is there a free ASTER alternative?

Yes. multiseatcom is free and open source under the MIT license, for private and commercial use. It covers two people per PC; ASTER covers up to 12.

### What is multiseat?

Multiseat means one computer serving several people at once, each with their own monitor, keyboard and mouse. Each such place is called a seat.

### Do I need a second graphics card or a virtual machine?

No. Both desktops run on the same Windows and the same graphics card.

### Can we both play games?

We do not know yet how well. Performance and anti-cheat are untested, so please try it and report what you find.

### Does my Windows license allow this?

Child sessions are a documented Windows feature. Whether two people at once fits the terms of your Windows license is a separate question. For an office, ask whoever handles your licensing.

## What comes next

A paid plan with a monthly subscription is planned on top of the free version, for things like managing several PCs. And there is an odd idea we like: give the second seat to an AI, so that it works at its own desk, in its own account, without grabbing your mouse. Both are in the [roadmap](ROADMAP.md).

## Star it, break it, fix it

If this ended a fight in your home, [leave a star](https://github.com/Hyunki6040/multiseat-com). Stars are how the next pair of siblings finds it.

If it started one, press **Settings → Copy diagnostics** and [open an issue](https://github.com/Hyunki6040/multiseat-com/issues/new/choose). Pull requests are welcome; [CONTRIBUTING](CONTRIBUTING.md) has the rules, and there are few.

---

ASTER is a trademark of its owner. multiseatcom is not affiliated with ASTER or Microsoft. [MIT license](LICENSE).
