---
title: 1台のPCを2人で同時に使う方法
description: 1台のパソコンにモニター、キーボード、マウスを2組つなぎ、2人で同時に使う方法。必要なもの、手順、Steamを2人で別々に使う方法をまとめました。
lang: ja
topic: two-people
---

# 1台のPCを2人で同時に使う方法

*最終更新: 2027年1月2日、バージョン0.3.0*

1台のPCにモニター、キーボード、マウスを2組つなぎ、マルチシートソフトを入れると、2人で同時に使えます。無料ソフトmultiseatcomなら、2人目は2台目のモニターで自分のWindowsアカウントにサインインします。1人目は、そのまま作業を続けられます。

## 必要なもの

- 64ビット版Windows 11のPC
- モニター2台
- キーボード2台とマウス2台。2人目の分はUSBケーブルかUSBレシーバー式。Bluetoothは使えません
- パスワードのある2つ目のWindowsアカウント

グラフィックボードの追加や仮想マシンは要りません。

## 手順

1. Windowsの**設定 → アカウント → 他のユーザー**でアカウントを追加し、一度サインインします。
2. [multiseatcom](https://github.com/Hyunki6040/multiseat-com/releases/latest)をダウンロードして実行します。
3. **PC 2アカウント設定**を押し、そのアカウントとパスワードを入力します。
4. **サービスをインストール**を押し、管理者の確認で許可します。
5. **2人**を選び、モニター、キーボード、マウスを1つずつPC 2へドラッグします。
6. 右上を**オン**にして、**適用**を押します。

どのキーボードがどのカードか分からないときは、何かキーを押してください。そのカードが光ります。

![モニター、キーボード、マウスをPC 1とPC 2に分けるmultiseatcomの画面](../images/ja_light.png)

## Steamを2人で別々に使う

Steamは1台のPCで1つしか動きません。そこで、PC 2用のコピーを作ります。

1. Steamのフォルダーを`C:\Steam-PC2`にコピーします。`steamapps`、`userdata`、`config`、`logs`、`dumps`は除きます。
2. [`tools/steam-pc2.ps1`](https://github.com/Hyunki6040/multiseat-com/blob/main/tools/steam-pc2.ps1)をダウンロードし、管理者のPowerShellで実行します。

```powershell
powershell -ExecutionPolicy Bypass -File steam-pc2.ps1 -User "PC 2のアカウント"
```

これで、いつものSteamアイコンから、それぞれのSteamが開きます。Steamアカウントは1人1つ必要です。multiseatcomを削除する前に、同じスクリプトを`-Undo`付きで一度実行してください。

## 2人でゲームはできますか？

性能はまだ測っていません。CPUとグラフィックボードは2人で分け合い、PC 2の画面はWindowsのリモートデスクトップ機能を通ります。アンチチートのあるゲームは未確認で、起動を拒否されるかもしれません。PC 2は、文書作成、宿題、ネットに使うのが無難です。

## PC 2でアプリが開かないとき

同じアカウントが別の画面にもサインインしていて、そちらでアプリが開いている可能性があります。PC 2のmultiseatcomの画面で**残りをサインアウト**を押してください。

[プロジェクトへ戻る](https://github.com/Hyunki6040/multiseat-com/blob/main/README.ja.md) · [ASTERの代替ソフト](aster-alternative.md)
