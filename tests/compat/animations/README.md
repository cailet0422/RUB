# CSS and Web Animations

Tests use a real RUB window to check keyframe interpolation, frame progression, style layers, playback position, and promise settlement. The server binds only to `127.0.0.1`. The shared harness creates a temporary profile and dedicated Xvfb display. Linux requires Python 3, Pillow, xdotool, xauth, xvfb-run, and the browser binary.

```sh
python3 -B tests/compat/animations/run.py ./target/debug/rub --json /tmp/rub-animations.json
python3 -B tests/compat/animations/run.py /usr/bin/chromium --chromium --json /tmp/chromium-animations.json
python3 -B tests/compat/animations/run.py ./target/debug/rub --components --json /tmp/rub-components.json
python3 -B tests/compat/animations/timeline.py ./target/debug/rub --media --json /tmp/rub-timeline.json
python3 -B tests/compat/animations/lifecycle.py ./target/debug/rub --event-rounds 64 --discard --json /tmp/rub-animation-memory.json
python3 -B tests/compat/wpt/run.py ./target/debug/rub --root "$WPT_ROOT" --suite tests/compat/animations/wpt.txt --json /tmp/rub-animation-wpt.json
```

- `run.py` records actual and expected values for each failure and exits with code 1 if any check fails. A browser that cannot finish the script triggers a timeout.
- Visual checks cover negative CSS delays, scripted intermediate positions, completion, cancellation, 2D and 3D transforms, and stacking contexts from `translateZ(0)`. Checkboxes, radio buttons, sliders, and progress bars test `accent-color` inheritance, changes, and `currentColor`. A different colored reference line identifies each stage. The harness reads X11 pixels immediately when the line appears, with no retries for the expected result.
- JavaScript cases repeatedly finish, play, and cancel in one task. Each playback must handle its `ready` and `finished` promises separately, preserve timestamps and order for `finish`, `cancel`, and `remove` events, and allow callbacks to change playback again.
- `--components` uses the actual space bar to play and pause a loading indicator, open and close panels, reverse transitions, and dismiss notifications. It distinguishes cancellation after hiding or removing finished elements from removal during playback. It records `isTrusted` separately for keyboard events and browser-generated clicks. New and newly visible elements and nested `@starting-style` rules are checked at start, mid-animation, event delivery, and final rendering. Runs only on local pages.
- The `query-*` cases in `--components` check `getAnimations()` for scripted effects on elements, subtrees, documents, and shadow roots. They cover chronological order, object identity, cancellation, retargeting, removal and reinsertion, fill modes, and invalid pseudo-element filters. Run the 17 related WPT files in `waapi-get.txt` using the shared runner’s `--suite` option. Avoid counting these results twice.
- `timeline.py` checks custom document timelines, large origins, seeking, speed, and suspended and resumed rendering across two tabs. It navigates during an iframe visibility event and verifies the new document appears. On older builds without the event, a fallback keystroke reads the clock while the event test remains failed. `--media` uses FFmpeg with libvpx and libopus to generate short WebM video and separate Ogg audio. Both clocks must advance in the background without pause events. Muted playback cannot measure speaker output.
- `lifecycle.py` repeats eight cycles of playing, canceling, and removing 64 effects and detaching infinitely animating elements. It records median process-tree PSS and RSS from three samples in MiB. Process-level measurements cannot prove collection of individual objects.
- `--event-rounds 64` cancels each animation twice and removes its element before the next frame in 64 batches of 64. Each batch must deliver exactly one cancellation per animation. After 4,096 events, two extra frames check for duplicates.
- `--discard` opens a separate tab and measures memory after 94 and 154 seconds, accounting for 1-minute sleep, 2-minute discard, and policy check intervals. Reselecting the original tab must issue a fresh request and advance a new timeline before closing. Omit the option to skip these waits.
- `wpt.txt` separately checks 40 public WPT files that previously stalled at `animation.pause()`, one container unit test, and 12 Animation and AnimationPlaybackEvent interface files. Set `WPT_ROOT` to a local checkout matching the shared WPT runner’s `REVISION` or a verified test database. These files overlap the full compatibility run. Keep the totals separate.

## Criteria and limitations

Compare the DOM and rendered results with [Web Animations timing](https://drafts.csswg.org/web-animations-1/#timing-model), [effect composition](https://drafts.csswg.org/web-animations-1/#combining-effects), and [CSS animation order](https://drafts.csswg.org/css-animations-2/#animation-composite-order). In Chromium 156, `waapi/css-layers` initially showed 80px when a CSS animation followed a scripted effect on the same property. Reversing the order in `waapi/css-first` showed the script’s 40px. In both cases the test expects scripted effects to compose after CSS animations with an owning element, independently of the control result.

Checks include the origin of `effect.getComputedTiming().startTime` relative to the document timeline. Chromium 156 leaves this property undefined, which affects `waapi/effect-boundaries`. If a keyboard-activated button in RUB produces a click with a false `isTrusted` value, `components/trusted-activation` fails. The test preserves real-input requirements for downloads and permissions.

Script queries create the corresponding `CSSAnimation` and `CSSTransition` objects for CSS-initiated effects. Tests cover object persistence, matching repeated names from the end, positions after delay and duration changes, distinct `::before` effects, and rendered results after pausing, seeking, and canceling. Transitions sort by generation and property name. Tests include delayed zero-duration transitions.

Chrome for Testing 159 also differs in repeated-name object associations, composition order, and `getComputedTiming()` properties. Keep control results separate from expected values. Further testing is needed for direct scripted effects on all pseudo-elements, scroll timelines, recalculating CSS variables during playback, and full event ordering.
