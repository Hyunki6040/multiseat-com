<p align="center"><img src="docs/images/banner.png" alt="multiseatcom: 컴퓨터 한 대를 두 사람이 쓰는 무료 오픈소스 ASTER 대안" width="800"></p>

<h1 align="center">multiseatcom</h1>

<p align="center"><b>컴퓨터 한 대로 두 명이 동시에. 무료 오픈소스 ASTER 대안입니다.</b></p>

<p align="center"><a href="https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe"><b>다운로드</b></a> · <a href="#설치">설치</a> · <a href="#못-하는-것">못 하는 것</a> · <a href="ROADMAP.md">로드맵</a></p>

<p align="center"><a href="README.md">English</a> · 한국어 · <a href="README.ja.md">日本語</a> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

multiseatcom은 Windows PC 한 대를 두 사람이 동시에 따로 쓰게 해 주는 무료 오픈소스 멀티시트 프로그램입니다. 모니터, 키보드, 마우스를 하나씩 더 꽂으면 두 번째 사람이 자기 Windows 계정으로 자기 바탕 화면을 씁니다. 상용 프로그램 ASTER의 2인용 대안이고, 라이선스는 MIT입니다.

이름은 웹사이트 주소처럼 생겼지만 아닙니다. `.com`을 살 돈으로 마우스를 하나 더 샀습니다.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ko_dark.png">
  <img src="docs/images/ko_light.png" alt="모니터, 키보드, 마우스, 스피커를 PC 1과 PC 2로 나누는 multiseatcom 제어 창" width="760">
</picture>

## 이런 상황이라면

- **동생이 "한 판만"이라고 했습니다.** 세 시간 전 일입니다. 이제 동생 자리를 따로 주면 됩니다. 협상은 끝났습니다.
- **사무실에 신입이 왔는데 PC는 다음 달에 옵니다.** 본체는 하나, 모니터는 두 대. 오늘부터 일할 수 있습니다. 죄송합니다, 신입 님.
- **배우자가 "잠깐만 쓸게"라고 했습니다.** 돌아와 보니 탭 47개가 닫혀 있습니다. 계정이 다르면 탭도 무사합니다.
- **본체는 좋은데 혼자 쓰기 아깝습니다.** 16코어로 메일을 읽고 계신다면 절반은 나눠 줘도 티가 안 납니다.

## 할 수 있는 것

지금 있는 기능은 전부 무료이고, 앞으로도 무료입니다.

| 기능 | 설명 |
|---|---|
| 복제, 확장, 2인 모드 | 버튼 하나로 바꿉니다 |
| 끌어서 나누기 | 모니터, 키보드, 마우스 카드를 상대 쪽에 놓으면 넘어갑니다 |
| 사람마다 다른 스피커 | 스피커 하나를 왼쪽과 오른쪽으로 나눌 수도 있습니다 |
| 사람마다 다른 음량 | 0이면 음소거. 누구에게 쓸지는 묻지 않겠습니다 |
| 클립보드 공유 켜고 끄기 | 꺼 두면 서로 복사한 내용을 못 봅니다 |
| 프로필 3개 | 평일용, 주말용, 화해용 |
| 긴급 복구 | `Ctrl+Alt+Shift+F12`를 누르면 모든 장치가 PC 1로 돌아옵니다 |
| 자동 되돌리기 | 업데이트가 실패하면 이전 버전으로 돌아갑니다 |

## 설치

**준비물:** 64비트 Windows 11, 모니터 2대, USB 키보드와 마우스 2벌, 암호가 있는 두 번째 Windows 계정. PIN만으로는 안 됩니다.

1. [multiseat-com.exe](https://github.com/Hyunki6040/multiseat-com/releases/latest/download/multiseat-com.exe)를 받아 실행합니다. 아직 코드 서명이 없어서 SmartScreen 경고가 뜰 수 있습니다. 불안하면 [직접 빌드](CONTRIBUTING.md#build)하세요.
2. **PC 2 계정 입력**를 누르고 두 번째 사람의 계정과 암호를 입력합니다.
3. **서비스 설치**를 누릅니다. 관리자 확인 창이 한 번 뜹니다.
4. **2인**을 고르고, 두 번째 사람의 장치를 PC 2로 끌어 놓습니다.
5. 오른쪽 위를 **켜짐**으로 바꾸고 **적용**을 누릅니다.

화면은 Windows 표시 언어를 따라 한국어, 영어, 일본어, 러시아어, 스페인어로 나옵니다. 제거하려면 관리자 터미널에서 실행하세요.

```powershell
& "$env:ProgramFiles\multiseat-com\multiseat-com.exe" remove
```

## 못 하는 것

설치하기 전에 읽어 두면 서로 시간을 아낍니다.

- **두 명까지입니다.** Windows가 [child session을 한 번에 하나만](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions) 허용합니다. 셋 이상이면 ASTER가 맞습니다.
- **블루투스 키보드와 마우스는 PC 2에서 안 됩니다.** USB 케이블이나 USB 수신기를 쓰세요.
- **게임 성능은 아직 재지 않았습니다.** PC 2 화면은 Windows 원격 데스크톱 기능을 거칩니다. 안티치트가 있는 게임은 시험하지 않았고, 거부될 수 있습니다.
- **Steam은 PC 한 대에 하나만 실행됩니다.** PC 2에는 [전용 복사본](docs/ko/one-pc-two-people.md#스팀을-둘이-따로-켜기)이 필요합니다.
- **소리를 따로 내려면** Steam과 함께 설치되는 가상 스피커 "Steam Streaming Speakers"가 필요합니다.
- **PC 1에서 로그아웃하면 PC 2도 끝납니다.** 누나의 권력이 여기서 나옵니다.
- Windows 11 Pro PC 한 대에서 만들고 썼습니다. Home과 Windows 10은 시험하지 않았습니다.

## 자주 묻는 질문

### 컴퓨터 한 대로 두 명이 동시에 쓸 수 있나요?

네. 모니터, 키보드, 마우스를 한 벌 더 연결하고 multiseatcom을 설치하면 됩니다. 두 사람이 서로 다른 Windows 계정으로 각자 바탕 화면을 씁니다. 자세한 순서는 [컴퓨터 한 대로 두 명이 쓰는 방법](docs/ko/one-pc-two-people.md)에 있습니다.

### ASTER 대신 쓸 수 있나요?

두 명이 쓴다면 대안이 됩니다. 세 명 이상이거나 블루투스 입력 장치를 써야 하면 아닙니다. [ASTER 대안 비교](docs/ko/aster-alternative.md)에 정리했습니다.

### 정말 무료인가요?

네. MIT 라이선스이고 개인과 회사 모두 무료입니다. 나중에 월 구독 유료 버전을 계획하고 있지만, 지금 있는 기능은 무료 버전에 그대로 남습니다. [로드맵](ROADMAP.md)을 보세요.

### Windows 라이선스는 괜찮나요?

child session은 Microsoft가 문서로 공개한 기능입니다. 다만 두 사람이 동시에 쓰는 것이 내 Windows 라이선스 조건에 맞는지는 별개입니다. 회사에서 쓰려면 라이선스 담당자에게 확인하세요.

## 별 하나만

동생과의 평화 협정에 도움이 됐다면 [Star](https://github.com/Hyunki6040/multiseat-com)를 눌러 주세요. 다른 집 동생도 이 프로그램을 찾을 수 있게 됩니다.

버그를 찾았다면 설정의 **진단 정보 복사**를 눌러 [이슈](https://github.com/Hyunki6040/multiseat-com/issues/new/choose)에 붙여 넣어 주세요. 한국어로 써도 됩니다. 코드를 보태고 싶다면 [CONTRIBUTING](CONTRIBUTING.md)부터 읽어 주세요.

---

ASTER는 해당 권리자의 상표입니다. multiseatcom은 ASTER나 Microsoft와 관계가 없습니다. [MIT 라이선스](LICENSE).
