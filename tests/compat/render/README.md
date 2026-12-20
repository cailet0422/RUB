# Responsive layout and CSSOM regression tests

Prepare the [local environment](../wpt/README.md) and run from the RUB repository root. Tests use a temporary profile and Xvfb. Omit `--bench` to test correctness only.

```bash
python3 -B tests/compat/render/run.py target/release/rub --json /tmp/render.json --bench
python3 -B tests/compat/render/run.py /usr/bin/chromium --chromium --json /tmp/render-chromium.json
```

`index.html` reads the page’s DOM and CSSOM, checks hit targets and element geometry, and records exceptions and expected versus actual values per test in JSON. Failures return exit code 1. Both browsers use identical expectations. Passing in one browser alone cannot establish standards compliance.

- Resize the viewport and containers. Check styles and scroll states under different names, nesting, and conditions.
- Check placeholder sizes, remembered intrinsic sizes, events, scripted size requests, and suppression of clicks on hidden children as regions move offscreen and back.
- Build expressions and transforms with CSS Typed OM. Compare declared styles, computed styles, and rendered dimensions. Cover incompatible units and types, custom properties, and circular references.
- Check column breaks, bidirectional text, inserted elements, anchor positioning, and position fallbacks.

The benchmark repeatedly changes styles and reads layout on a page with 320 article cards. Results include per-operation timings, medians, and sums of measured dimensions. Use identical environments and check sums and correctness first. Measure debug and release builds separately and exclude runs that overlap compilation.
