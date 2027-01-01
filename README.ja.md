<p align="center"><img src="docs/images/banner.png" alt="multiseatcom: 1台のPCを2人で使う、無料・オープンソースのASTER代替ソフト" width="800"></p>

<h1 align="center">multiseatcom</h1>

<p align="center"><b>1台のPCを2人で同時に。無料・オープンソースのASTER代替ソフトです。</b></p>

<p align="center"><a href="https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe"><b>ダウンロード</b></a> · <a href="#インストール">インストール</a> · <a href="#できないこと">できないこと</a> · <a href="ROADMAP.md">ロードマップ</a></p>

<p align="center"><a href="README.md">English</a> · <a href="README.ko.md">한국어</a> · 日本語 · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

multiseatcomは、1台のWindows PCを2人で同時に、別々に使えるようにする無料・オープンソースのマルチシートソフトです。モニター、キーボード、マウスをもう1組つなぐと、2人目は自分のWindowsアカウントで自分のデスクトップを使えます。2人で使う場合の、市販ソフトASTERの代わりになります。ライセンスはMITです。

名前はサイトのアドレスに見えますが、違います。`.com`を買うお金で、マウスをもう1個買いました。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ja_dark.png">
  <img src="docs/images/ja_light.png" alt="モニター、キーボード、マウス、スピーカーをPC 1とPC 2に分けるmultiseatcomの画面" width="760">
</picture>

## こんなこと、ありませんか

- **弟が「あと1回だけ」と言いました。** 3時間前の話です。弟の席を用意すれば、停戦成立です。
- **新人は今日から、新しいPCは来月から。** 本体は1台、モニターは2台。今日から働けます。すみません、新人さん。
- **家族が「ちょっとだけ貸して」と言いました。** 戻ってきたら、タブが47個消えていました。アカウントが別なら、タブも無事です。
- **16コアでメールを読んでいます。** 半分貸しても、たぶん気づきません。

## できること

下の機能はすべて無料で、これからも無料です。

| 機能 | 内容 |
|---|---|
| 複製、拡張、2人モード | ボタン1つで切り替え |
| ドラッグで受け渡し | モニター、キーボード、マウスのカードを反対側に置くだけ |
| 人ごとのスピーカー | 1組のスピーカーを左右に分けることもできます |
| 人ごとの音量 | 0でミュート。誰に使うかは聞きません |
| クリップボード共有のオンとオフ | オフなら、相手のコピーした内容は見えません |
| プロファイル3つ | 平日用、週末用、仲直り用 |
| 緊急復旧 | `Ctrl+Alt+Shift+F12`で全デバイスがPC 1に戻ります |
| 更新の自動取り消し | 新しい版が動かなければ、前の版に戻ります |

## インストール

**必要なもの:** 64ビット版Windows 11、モニター2台、キーボードとマウス2組（2人目の分はUSB）、パスワードのある2つ目のWindowsアカウント。PINだけでは使えません。

1. [multiseat-com.exe](https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe)をダウンロードして実行します。まだコード署名がないため、SmartScreenの警告が出ることがあります。[自分でビルド](CONTRIBUTING.md#build)することもできます。
2. **PC 2アカウント設定**を押し、2人目のアカウントとパスワードを入力します。
3. **サービスをインストール**を押します。管理者の確認が1回出ます。
4. **2人**を選び、2人目のデバイスをPC 2へドラッグします。
5. 右上のボタンを**オン**にして、**適用**を押します。

画面はWindowsの表示言語に合わせて、日本語、英語、韓国語、ロシア語、スペイン語で表示されます。削除するときは、管理者のPowerShellで実行してください。

```powershell
& "$env:ProgramFiles\multiseat-com\multiseat-com.exe" remove
```

## できないこと

インストールの前に読むと、お互いの時間を節約できます。

- **2人までです。** Windowsは[child session](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions)を同時に1つしか許可しません。3人以上ならASTERが向いています。
- **BluetoothのキーボードとマウスはPC 2では使えません。** USBケーブルかUSBレシーバーを使ってください。
- **ゲームの性能はまだ測っていません。** PC 2の画面はWindowsのリモートデスクトップ機能を通ります。アンチチートのあるゲームは未確認で、起動を拒否されるかもしれません。
- **Steamは1台のPCで1つしか動きません。** PC 2には[専用のコピー](docs/ja/one-pc-two-people.md#steamを2人で別々に使う)が必要です。
- **音を別々に出すには**、Steamに付いてくる仮想スピーカー「Steam Streaming Speakers」が必要です。
- **PC 1がサインアウトすると、PC 2も終わります。** 兄や姉の権力はここから来ます。
- Windows 11 Proの1台で作り、そこで使ってきました。HomeとWindows 10は未確認です。

## よくある質問

### 1台のPCを2人で同時に使えますか？

はい。モニター、キーボード、マウスをもう1組つなぎ、multiseatcomを入れます。2人がそれぞれのWindowsアカウントで、自分のデスクトップを使います。手順は[1台のPCを2人で同時に使う方法](docs/ja/one-pc-two-people.md)にあります。

### ASTERの代わりになりますか？

2人で使うなら、なります。3人以上の場合や、PC 2でBluetoothの入力機器が必要な場合はなりません。[ASTERの代替ソフトの比較](docs/ja/aster-alternative.md)にまとめました。

### 本当に無料ですか？

はい。MITライセンスで、個人でも会社でも無料です。将来、月額の有料版を計画していますが、今ある機能は無料版に残ります。[ロードマップ](ROADMAP.md)をご覧ください。

### Windowsのライセンスは大丈夫ですか？

child sessionはMicrosoftが文書で公開している機能です。ただし、2人での同時利用がお使いのWindowsのライセンス条件に合うかどうかは別の問題です。会社で使うときは、ライセンスの担当者に確認してください。

## スターをください

家が平和になったら、[スター](https://github.com/Hyunki6040/multiseat-com)を押してください。よその家の弟も、このソフトを見つけやすくなります。

うまく動かないときは、設定の**診断情報をコピー**を押して[issue](https://github.com/Hyunki6040/multiseat-com/issues/new/choose)に貼ってください。日本語の訳の直しも歓迎です。コードを書く方は[CONTRIBUTING](CONTRIBUTING.md)からどうぞ。

---

ASTERは権利者の商標です。multiseatcomはASTERともMicrosoftとも関係ありません。[MITライセンス](LICENSE)。
