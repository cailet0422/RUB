# RUB Hangul Fallback

RUB uses this compressed, single-weight subset only when the requested and installed fonts cannot draw a Hangul character. The engine verifies and expands it once per process. It does not register a system font, contact a font server or add a face to the page’s `document.fonts`.

The source is face 1 of Noto Sans CJK Regular 2.004 (Korean), distributed in Debian 13 as `fonts-noto-cjk` version `1:20240730+repack1-1`. The [SIL Open Font License and copyright](../../../docs/hangul-license.md) cover this modified font. RUB includes this notice in the engine licenses on `rub://about`.

## Reproduce the subset

Use Debian 13 with `python3-fonttools` 4.57.0, `python3-brotli` 1.1.0 and the pinned font package. Run these commands from the repository root.

```sh
/usr/bin/python3 vendor/servo-fonts/hangul/subset-font.py
sha256sum vendor/servo-fonts/hangul/hangul.woff2
```

The script checks the source SHA-256, renames the family, removes hinting, retains the shaping rules and verifies the modern syllable and compatibility Jamo ranges. The resulting file contains 11,740 Unicode code points including all 11,172 modern Hangul syllables. Its SHA-256 is `40a04d0bf22f8a62d89c85a70b59201e3d7173c46241ddf21e2ff7a3c0969d84`.

The subset covers Hangul. Other scripts and Hanja still require suitable installed fonts or web fonts.
