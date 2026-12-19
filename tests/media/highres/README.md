# 10비트 MP4 재생 검사

FFmpeg 7.1 이상에 libsvtav1과 libx265가 필요합니다. VVenC 1.14의 `vvencapp`이 PATH에 없으면 `VVENCAPP`에 절대 경로를 지정합니다. 아래 명령은 저장소 루트에서 실행하세요.

```bash
samples=$(mktemp -d)
bash tests/media/highres/generate.sh "$samples"
python3 -B tests/media/highres/run.py "$samples" --offline "$samples/RUB-10bit.html"
```

생성된 HTML을 RUB에서 Ctrl+O로 열고 **검사 시작**을 누릅니다. HTML 하나에 합성한 MP4 여섯 개와 검사 스크립트가 들어 있습니다. 외부 서버로 결과를 전송하지 않습니다. 이 방식은 다른 PC와 Windows에서도 사용할 수 있습니다.

자동 검사는 Python 3.11 이상과 [Linux 메모리 측정 도구](../../../docs/memory.md)의 실행 환경을 사용합니다. 임시 프로필과 로컬 HTTP 서버로 돌리며 Xvfb와 Mesa 소프트웨어 렌더러를 사용합니다. 데이터 URL을 사용하는 오프라인 HTML 검사와 메모리 수치가 다를 수 있습니다.

```bash
xvfb-run -a -s '-screen 0 1400x900x24' python3 -B tests/media/highres/run.py \
  "$samples" --binary target/release/rub --json "$samples/playback.json"
xvfb-run -a -s '-screen 0 1400x900x24' python3 -B tests/media/highres/run.py \
  "$samples" --binary target/release/rub --pixels --json "$samples/pixels.json"
```

- 2초 길이의 합성 패턴과 AAC를 사용합니다. 1920×1080은 30fps, 3840×2160은 24fps이며 VVC는 모든 프레임을 독립적으로 부호화합니다.
- 각 검사에서 종료 이벤트와 재생 위치, 프레임 크기, 재생 통계를 검사합니다. `--pixels`가 있으면 130ms마다 캔버스에 표본을 그려 서로 다른 픽셀이 두 번 이상 관찰되는지도 확인합니다. 픽셀을 읽으면 영상 변환과 복사에 추가 시간이 들어갑니다.
- `elapsed - started`는 첫 재생부터 종료까지 걸린 시간입니다. `frames`와 `dropped`는 재생 경로가 보고한 프레임 수입니다. 운영체제의 최종 표시 횟수와 다를 수 있으며, 버려진 프레임을 보고하지 않는 디코더도 있습니다.
- `peakPssMiB`는 해당 샘플 로드부터 완료까지 약 150ms 간격으로 읽은 브라우저 프로세스 트리의 최대 PSS입니다. 앞서 재생한 샘플의 캐시도 포함될 수 있습니다. 소스 해상도로 디코딩하고 창에 맞춰 축소해서 표시합니다.
- 이 검사는 짧은 샘플의 동작을 확인합니다. 장시간 스트리밍, 4K 모니터 출력, HDR이나 실제 하드웨어 디코더 성능은 별도로 측정해야 합니다.
