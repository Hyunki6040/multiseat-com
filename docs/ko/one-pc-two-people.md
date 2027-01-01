---
title: 컴퓨터 한 대로 두 명이 동시에 쓰는 방법
description: 본체 하나에 모니터, 키보드, 마우스를 두 벌 연결해 두 사람이 따로 쓰는 방법. 준비물, 설치 순서, 스팀을 둘이 따로 켜는 법까지 정리했습니다.
lang: ko
topic: two-people
---

# 컴퓨터 한 대로 두 명이 동시에 쓰는 방법

*마지막 수정: 2027년 1월 2일, 버전 0.3.0 기준*

컴퓨터 한 대에 모니터, 키보드, 마우스를 두 벌 연결하고 멀티시트 프로그램을 설치하면 두 명이 동시에 쓸 수 있습니다. 무료 프로그램 multiseatcom을 쓰면 두 번째 사람이 두 번째 모니터에서 자기 Windows 계정으로 로그인합니다. 첫 번째 사람은 하던 일을 그대로 하면 됩니다.

## 준비물

- 64비트 Windows 11 PC
- 모니터 2대
- 키보드 2개와 마우스 2개. 두 번째 사람 것은 USB 케이블이나 USB 수신기 방식이어야 합니다. 블루투스는 안 됩니다
- 암호가 있는 두 번째 Windows 계정

그래픽 카드를 하나 더 사거나 가상 머신을 깔 필요는 없습니다.

## 본체 하나로 투컴 만들기

1. Windows **설정 → 계정 → 다른 사용자**에서 계정을 하나 더 만들고 한 번 로그인합니다.
2. [multiseatcom](https://github.com/Hyunki6040/multiseat-com/releases/latest)을 받아 실행합니다.
3. **PC 2 계정 입력**를 누르고 그 계정과 암호를 입력합니다.
4. **서비스 설치**를 누르고 관리자 확인 창에서 허용합니다.
5. **2인**을 고르고 모니터, 키보드, 마우스를 하나씩 PC 2로 끌어 놓습니다.
6. 오른쪽 위를 **켜짐**으로 바꾸고 **적용**을 누릅니다.

어느 키보드가 어느 카드인지 모르겠다면 아무 키나 눌러 보세요. 그 키보드의 카드에 불이 들어옵니다.

![모니터, 키보드, 마우스를 PC 1과 PC 2로 나누는 multiseatcom 창](../images/ko_light.png)

## 스팀을 둘이 따로 켜기

Steam은 PC 한 대에서 하나만 실행됩니다. 그래서 PC 2용 복사본을 만듭니다.

1. Steam 폴더를 `C:\Steam-PC2`로 복사합니다. `steamapps`, `userdata`, `config`, `logs`, `dumps` 폴더는 뺍니다.
2. [`tools/steam-pc2.ps1`](https://github.com/Hyunki6040/multiseat-com/blob/main/tools/steam-pc2.ps1)을 받아 관리자 PowerShell에서 실행합니다.

```powershell
powershell -ExecutionPolicy Bypass -File steam-pc2.ps1 -User "PC 2 계정"
```

이제 평소 쓰던 Steam 아이콘을 누르면 사람에 맞는 Steam이 열립니다. Steam 계정은 각자 있어야 합니다. multiseatcom을 제거하기 전에는 같은 스크립트를 `-Undo`로 한 번 실행하세요.

## 둘이 같이 게임할 수 있나요?

아직 성능을 재지 않았습니다. CPU와 그래픽 카드를 둘이 나눠 쓰고, PC 2 화면은 Windows 원격 데스크톱 기능을 거칩니다. 안티치트가 있는 게임은 시험하지 않았고, 실행을 거부할 수 있습니다. PC 2는 문서 작업, 숙제, 인터넷 용도가 무난합니다.

## PC 2에서 앱이 안 열릴 때

같은 계정이 다른 화면에도 로그인되어 있고, 그쪽에 앱이 열려 있을 가능성이 큽니다. PC 2의 multiseatcom 창에서 **남은 로그인 정리**를 누르세요.

[프로젝트로 돌아가기](https://github.com/Hyunki6040/multiseat-com/blob/main/README.ko.md) · [ASTER 대안 비교](aster-alternative.md)
