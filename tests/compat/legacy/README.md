# Legacy document compatibility tests

Real browsers visit local pages on Linux. Install Xvfb, xauth, xdotool, and each browser’s runtime. Each browser uses its own temporary profile and display and sends requests to a random port on 127.0.0.1. Korean form text and cookies are synthetic test data.

```sh
python3 -B tests/compat/legacy/run.py target/release/rub --json /tmp/legacy-rub.json
python3 -B tests/compat/legacy/run.py /usr/bin/chromium --chromium --json /tmp/legacy-chromium.json
```

Any failed check returns exit code 1. The JSON `cases` field records each ID, expected value, actual value, and pass status. Pages that fail to report count as failures. Chromium provides a comparison. Both browsers use the same criteria and retain all failures.

| Test | Coverage |
| --- | --- |
| Document mode | Missing DOCTYPE, HTML 4.01 Transitional with and without a system identifier, Strict, and HTML5. Since `compatMode` alone cannot distinguish limited quirks from standards mode, tests also measure image heights in rows and cells. |
| Layout and styling | Body margins, link colors, image borders, table, row, and cell backgrounds, alignment, spacing, `center`, `font`, `nobr`, `xmp`, `listing`, lists, inline font tags, attribute removal, and CSS overrides. |
| DOM and forms | DOM0 events, named forms and frames, live collections of named anchors, `document.write`, radio buttons, options, resets, and encoding and line breaks in real GET and POST requests. |
| Encoding | Actual EUC-KR, windows-949, KS_C_5601-1987, Shift_JIS, GBK, ISO-8859-1, and UTF-8 bytes. Checks cover extended CP949 Hangul, BOM, HTTP header and meta precedence, external JS and CSS, and nested `@import` encoding. |
| Dynamic changes | Compare XML without a body and HTML body replacement. Set colors 200 times in a document with 500 links, then read the final link’s computed style. `elapsed_ms` is a single observation with no pass threshold. |

## Interpreting results

- Some conditions involving `document.all` produce the same result when the property is absent. RUB’s Servo engine implements `HTMLAllCollection`, so tests check actual lookups and HTMLDDA behavior. The [legacy DOM tests](../legacy_dom/README.md) also compare calls, dynamic changes, and rendering.
- In the Chromium 156 control run, some pages read the initial `body link` color but missed later changes or body replacement even after two frames. The test checks whether link color tracks the current body attribute. It reads no browsing history or private data.
- Legacy form tests check the destination page’s displayed text, the raw percent-encoded data received by the local server, and `_charset_`. Forms explicitly switching to UTF-8 have separate tests.

## References

- [HTML document modes](https://html.spec.whatwg.org/multipage/parsing.html#the-initial-insertion-mode) and [Quirks Mode](https://quirks.spec.whatwg.org/)
- [HTML rendering](https://html.spec.whatwg.org/multipage/rendering.html#the-page) and [legacy DOM APIs](https://html.spec.whatwg.org/multipage/obsolete.html#dom-document-anchors)
- [Encoding Standard](https://encoding.spec.whatwg.org/#euc-kr) and [CSS Syntax byte decoding](https://drafts.csswg.org/css-syntax-3/#input-byte-stream)
- [Form encoding selection](https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#picking-an-encoding-for-the-form) and [HTMLAllCollection](https://html.spec.whatwg.org/multipage/common-dom-interfaces.html#the-htmlallcollection-interface)
