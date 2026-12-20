# Legacy DOM and dynamic table tests

Tests open documents in RUB and check item order, object identity, layout after mutations, and rendered output. Use the same Linux environment as the [legacy document tests](../legacy/README.md). Image comparisons also require Python Pillow.

## Local regression tests

Run from the repository root. For Chromium comparisons, substitute `/usr/bin/chromium` for the binary and add `--chromium`.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/local.txt \
  --json /tmp/legacy-dom.json --save /tmp/legacy-dom-diff
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/links.txt \
  --json /tmp/legacy-links.json --save /tmp/legacy-links-diff
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/overrides.txt \
  --json /tmp/legacy-overrides.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/editing.txt \
  --json /tmp/legacy-editing.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/drag.txt \
  --json /tmp/legacy-drag.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/forms.txt \
  --json /tmp/legacy-forms.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/aria.txt \
  --json /tmp/legacy-aria.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/mathml.txt \
  --json /tmp/legacy-mathml.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/font-load.txt \
  --json /tmp/legacy-font-load.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/columns.txt \
  --json /tmp/legacy-columns.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/math-style.txt \
  --json /tmp/legacy-math-style.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/pi.txt \
  --json /tmp/legacy-pi.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/pi-html.txt \
  --json /tmp/legacy-pi-html.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/language.txt \
  --json /tmp/legacy-language.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/order.txt \
  --json /tmp/legacy-order.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/window-named.txt \
  --json /tmp/legacy-window-named.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/svg-paint.txt \
  --json /tmp/legacy-svg-paint.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/svg-units.txt \
  --json /tmp/legacy-svg-units.json
```

| File | Coverage |
| --- | --- |
| `document-all.html` | Falsy `document.all`, `typeof`, string conversion and exceptions on call, names containing Hangul and NUL, same-origin iframes, detached documents, XML, and shadow trees |
| `named-properties.html` | Differences between `document[name]` and `document.all[name]`, renaming and moving `object`, `embed`, and `img`, and live updates to existing collections |
| `table-cells.html` | Vertical alignment, scroll height, and position as replaced cell content grows or shrinks in HTML and CSS tables |
| `legacy-menu.html` | Pixel comparison against a static reference after `document.all` changes a Korean menu in HTML 4.01 |
| `collection-properties.html` | Read-only indices and names, strict-mode deletion, assignment on derived objects, and precedence of script-added properties |
| `input-names.html` | Form controls versus named HTML elements, method collisions, radio groups, empty names, and prototype replacement |
| `dataset.html` | Read, change, and remove `data-*` attributes on form inputs with digits and Hangul. Invalid names must leave unrelated attributes intact. |
| `enumeration.html` | Enumeration order and count for 100–2,000 inputs with Korean IDs and names. `medianMs` is the median of three timings and does not affect scoring. |
| `link-color.html`, `link-color-render.html` | `document.linkColor` and `body.link` reflection, body replacement, CSS precedence, and rendered Korean link colors against a static reference. No history access. |
| `named-overrides.html`, `form-groups.html` | Built-in method collisions with forms and data attributes, owner changes, past names, read-only properties, group identity after 128 renames, iframe prototypes, and separate receivers |
| `editing.html` | Autocapitalization and autocorrection after form owner changes, hidden input autocomplete tokens, Korean section names, default link and image draggability, and attribute callbacks |
| `drag.html` | Script-created DragEvent inheritance from MouseEvent, trust, cancellation, identity of the supplied DataTransfer, and URL list access |
| `drag-items.html` | Object identity across repeated reads and deletion of earlier entries, plus old object state after replacement or deletion |
| `form-state.html` | Ordering of external and nested inputs, name shadowing and past names, image button exceptions, owner changes, required fields, radio groups, and default submit buttons |
| `form-benchmark.html` | Associate 1,296 elements inside and outside a form, query methods and absent properties 512 times, then check enumeration of the last input’s name and ID. `buildMs`, `missesMs`, and `keysMs` are unscored timings. |
| `fieldset-state.html` | `:valid` and `:invalid` on all ancestors after removing or moving native controls and form-associated custom elements in nested fieldsets |
| `dataset-lookup.html` | Key conversion, case, mixed hyphens and characters, immediate reads after edits, and repeated lookups of late and missing keys among 256 attributes |
| `aria-defaults.html` | Default roles and ARIA strings on custom elements, author overrides, selectors, mutation observers, independent clones, and custom states |
| `mathml.html` | MathML element interfaces, data attributes, focus, events, and presentation attributes including color and font size |
| `inline-if.html` | CSS `if()` condition combinations, cycles, unselected branches, registered custom properties, sibling reordering, and blocking image selection through attribute values. See `inline-if-wpt.txt` for related WPT files. |
| `system-fonts.html` | Six CSS system font keywords in Canvas, OffscreenCanvas, and FontFaceSet. RUB uses the platform system-ui font and configured base size, applying x-small for small-caption and small for the others. OS theme sizes may differ. |
| `column-edges.html` | Multicolumn block, flex, and grid fragment positions and dimensions under borders, padding, writing modes, break avoidance, and cloned decorations |
| `column-children.html` | Geometry and click targets of child blocks and flex and grid items across columns, including updates after changing column height or item order |
| `column-forced.html` | Forced column breaks in blocks and flex and grid rows in auto-height containers, precedence over break avoidance, and layout after property removal |
| `column-containment.html` | Whether size-contained blocks and flex and grid rows stay intact at column boundaries, plus inline-size containment, vertical writing, overflow hit testing, and clipping |
| `font-load.html` | CSS font load results and events, deletion, and reinsertion using embedded test fonts and corrupt data |
| `font-cycle.html` | Initial readiness of an empty document versus font loading, and events for simultaneous CSS and script requests |
| `font-face-order.html` | CSS-connected fonts appear first in document order while script-added fonts retain insertion order as sheets and rules change. |
| `font-bulk.html` | Parallel loads from two sheets, per-rule success and failure, and state of remaining, new, and scripted fonts after replacing a sheet |
| `font-descriptors.html` | Descriptor constructors, setters, stylesheet serialization, retained font properties after rule deletion, and invalid values |
| `font-variants.html` | Selection by width, slope, weight, and Unicode range, mixed Korean and English fallback, and width after dynamic weight changes |
| `font-selection.html` | FontFaceSet.load() and check() style priority, weight search direction, variable ranges, Unicode subsets, and empty strings |
| `font-ranked.html` | 11-degree slope threshold, ranges spanning zero, small width and slope differences, and weight choices around 500. Compare explicit requests with actual widths after both fonts load. |
| `font-axes.html` | Width of X in the original variable font with weight and width axes clamped to explicit @font-face ranges. Covers reversed, fixed, and omitted ranges and font-variation-settings precedence. |
| `font-table.xht` | XHTML table cell text width after loading a font from an external sheet following layout, and restoration after removing the sheet |
| `font-demand.html` | On-demand CSS font loading by character range and family, direct requests, canvas, and rule removal and insertion |
| `font-onload.html` | Document load waits for used CSS fonts to succeed or fail and skips removed rules and unused fonts. |
| `font-cold.html` | Correct font width at first load for nested conditional stylesheets without prior font queries |
| `math-style.html` | Identity and mutation of inline style and Typed OM objects in HTML, SVG, and MathML |
| `font-query.html` | Family and Unicode range matching for `document.fonts.check()` and `load()`, including unselected and failed fonts |
| `radio-groups.html` | Form ownership after resetting the same ID, mutation observers, duplicate names, and radio groups before and after insertion into a document |
| `processing-instruction.html` | Processing instruction creation, validation of XML pseudo-attributes, character references, order, mutation observers, and cloning |
| `pi-html.html` | Processing instructions in documents and HTML fragments, conversion of invalid targets to comments, streaming, and serialization |
| `font-sources.html` | Source priority and fallback using two embedded fonts of different widths, shared URLs across rules, and completion with invalid URLs |
| `tabindex.html` | Default tab order in HTML, SVG, and MathML, partially numeric values, integer bounds, and reordering summaries in details elements |
| `math-presentation.html` | MathML display and script levels, inheritance in fractions and radicals, italic math symbols, and default annotation and error styles |
| `language.html` | CSS language in HTML and SVG, XPath xml:lang rules, XML inheritance, and attribute nodes |
| `order.html` | Document order for disconnected nodes and attributes, sibling moves, and XPath queries. Timings do not affect scoring. |
| `window-named.html` | HTML name attributes, IDs across namespaces including SVG and MathML, and live collection updates after insertion and deletion |
| `math-size.html` | OpenType MATH script scaling and fallback ratios, actual glyph widths, and CSS precedence in two custom fonts |
| `math-space.html` | Math space dimensions, CSS overrides, changing baselines, ignored percentages, and namespaces |
| `math-display.html` | Math and HTML display types, computed table values, pseudo-elements, and changes to math row spacing and width |
| `math-operator.html` | Operator spacing and margins, reversed rows, nested groups and scripts, and font size and attribute changes |
| `math-dictionary.html` | Operator dictionary spacing, contextual prefix, infix, and postfix forms, percentages, and dynamic updates |
| `math-row.html` | Dynamic changes to nested math rows and spaces, plus line height in ordinary text |
| `math-fraction.html` | Fraction bars and numerator and denominator baselines with a custom OpenType MATH font, attribute and display changes, and invalid child counts |
| `math-position.html` | Effects of absolutely or fixed-positioned descendants on numerator and denominator counts and layout |
| `svg-paint.html` | SVG linear and radial gradients, pattern lengths, units and repetition attributes, and read-only animated values |
| `xpath-sorting.html` | XPath sorting of reordered siblings and ID lists, namespace prefixes, and detached lists |
| `font-registry.html` | Removal and re-registration of script-loaded fonts, removal during loading, multiple rules for one font, and per-frame registrations |
| `svg-units.html` | SVG mask, clip path, and filter units and regions, plus enumeration and keyword reflection for filter primitives |
| `xpath-axes.html` | Axis-specific XPath name tests, attribute owners, neighboring nodes, and XML namespaces |

Local tests share only the WPT runner’s output format. Keep their totals separate from public WPT results. Check `summary` in the JSON for subtest failures and page errors, and `visual` under `cases` for image comparisons. The `--save` directory contains side-by-side captures for mismatches.

## Selected upstream WPT cases

`wpt.txt` checks [HTMLAllCollection](https://html.spec.whatwg.org/multipage/common-dom-interfaces.html#the-htmlallcollection-interface) and `document.all`. `collections.txt` covers related HTMLCollection, form, named document access, and data attribute behavior. `dataset.txt` adds attribute name validation and HTML, SVG, and MathML support. `named-access.txt` checks names involving iframes, form ownership, and document prototypes. `reactions.txt` checks callback order for custom elements when data attributes change. See also [Web IDL legacy platform objects](https://webidl.spec.whatwg.org/#legacy-platform-objects).

`editing-wpt.txt` checks DOM behavior of the [autocomplete attribute](https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#attr-fe-autocomplete), `autocapitalize`, `autocorrect`, and `draggable`. OS keyboards and saved autofill data are outside scope.

`drag-wpt.txt` checks the [DragEvent constructor and DataTransfer](https://html.spec.whatwg.org/multipage/dnd.html#the-dragevent-interface). Script-created events are untrusted. Physical pointer dragging and OS file transfers are outside scope.

`forms-wpt.txt` checks form ownership and names, radio groups, disabled fieldsets, and custom element validation. File selection and custom element upgrade cases can fail in a static environment.

`aria-wpt.txt` checks property definitions and values for [default ElementInternals accessibility semantics](https://html.spec.whatwg.org/multipage/custom-elements.html#accessibility-semantics). The DOM supports string properties. Only Servo-supported roles reach the accessibility tree. Element references and screen reader output are outside scope.

`mathml-wpt.txt` checks [MathML Core](https://w3c.github.io/mathml-core/) DOM interfaces and presentation attributes. Specialized typesetting such as fractions and scripts is outside this suite.

`math-space-wpt.txt` checks [math space](https://w3c.github.io/mathml-core/#space-mspace) attributes, baselines, CSS sizing, box spacing, and formula layout, including two reference images.

`math-display-wpt.txt` checks [math display values](https://w3c.github.io/mathml-core/#new-display-math-value), CSS display parsing, and pseudo-elements.

`math-operator-wpt.txt` tests spacing and dynamic changes in [math rows](https://w3c.github.io/mathml-core/#layout-of-mrow) and [operators](https://w3c.github.io/mathml-core/#embellished-operators). It covers explicit `lspace` and `rspace` lengths. Dictionary defaults and vertical script layout are separate.

`math-dictionary-wpt.txt` tests form selection and default spacing in the [MathML Core operator dictionary](https://w3c.github.io/mathml-core/#operator-dictionary-table) using visual equality comparisons and scripts.

`math-fraction-wpt.txt` checks [fraction layout](https://w3c.github.io/mathml-core/#fractions-mfrac) metrics, bar thickness, dynamic updates, and positioning. It excludes pages requiring `TestRendered` and `reftest-wait.js`, unavailable offline. Spacing based on ink bounds and stretchy operators are separate.

`column-edges-wpt.txt` compares [CSS fragmentation](https://drafts.csswg.org/css-break/) decorations and column breaks with references. WPT data must include the XHTML files under `css/reference`. The suite includes unimplemented cases such as splitting floats and line boxes.

`column-tiles-wpt.txt` compares flex and grid items across columns with references. Empty in-flow child boxes split across columns using the initial layout. The suite includes forced breaks and internal content reflow.

`font-load-wpt.txt` checks [CSS font loading](https://drafts.csswg.org/css-font-loading/) completion and failure events and stylesheet mutations. Two error tests intentionally request `/fonts/does-not-exist.ttf`, which the runner records as missing.

`font-matching-wpt.txt` checks [CSS font matching](https://drafts.csswg.org/css-fonts-4/#font-style-matching) by width, slope, weight search order, Unicode range downloads, and fallback, including glyph reference comparisons.

`math-style-wpt.txt` checks inline styles and Typed OM attached to MathML elements.

`pi-wpt.txt` covers reading, writing, validating, cloning, and range changes in [DOM processing instructions](https://dom.spec.whatwg.org/#interface-processinginstruction). The engine replaces lone UTF-16 surrogates with U+FFFD during string conversion, so tests expecting rejection can fail.

`pi-html-wpt.txt` checks [HTML parser](https://html.spec.whatwg.org/multipage/parsing.html#processing-instruction-open-state) recognition of processing instructions, line endings, terminators, and serialization.

`language-wpt.txt` complements local [XPath lang function](https://www.w3.org/TR/1999/REC-xpath-19991116/#function-lang) tests by checking that a single-node result is null when nothing matches.

`order-wpt.txt` checks [relative DOM node position](https://dom.spec.whatwg.org/#dom-node-comparedocumentposition). Run `order-large-wpt.txt` separately for XPath sorting of over 10,000 nodes.

`window-named-wpt.txt` checks multiple matches and renaming in [named access on Window](https://html.spec.whatwg.org/multipage/nav-history-apis.html#named-access-on-the-window-object).

`svg-paint-wpt.txt` checks [SVG paint servers](https://svgwg.org/svg2-draft/pservers.html) and initial length values. DOM attributes must reflect defaults without animation.

`svg-units-wpt.txt` checks DOM objects and attributes for [Filter Effects](https://drafts.csswg.org/filter-effects-1/) and [CSS Masking](https://drafts.csswg.org/css-masking-1/). The filter composite operator `lighter` uses 7 as in Firefox, preserving the existing `arithmetic` number. Rendering filters is outside scope.

Set `WPT_ROOT` to a WPT checkout or static file database matching the runner’s `REVISION`.

```sh
for suite in wpt collections dataset named-access reactions editing-wpt drag-wpt forms-wpt aria-wpt mathml-wpt math-space-wpt math-display-wpt math-operator-wpt math-dictionary-wpt math-fraction-wpt column-edges-wpt column-tiles-wpt font-load-wpt font-matching-wpt math-style-wpt pi-wpt pi-html-wpt language-wpt order-wpt window-named-wpt svg-paint-wpt svg-units-wpt; do
  python3 -B tests/compat/wpt/run.py target/release/rub \
    --root "$WPT_ROOT" --suite "tests/compat/legacy_dom/$suite.txt" \
    --json "/tmp/legacy-dom-$suite.json"
done
```
