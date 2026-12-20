# Extensions in the Servo build

RUB supports parts of Manifest V2 and V3. Check the source and permissions before installing. **RUB does not verify the publisher’s signature on the package.** Extensions that require browser control, background execution, or access to every site may not work as expected.

## Installation and permissions

- At `rub://extensions`, specify a store URL or ID, a local CRX, XPI, or ZIP file, or an unpacked folder. Chrome Web Store and Firefox Add-ons imports depend on each store’s download policy.
- RUB checks files after copying them to a separate folder. The permission prompt shows the name, version, source, RUB-generated ID, new tab override, extension storage use, and requested sites. The extension can run code that reads and changes page content on those sites, potentially on every port.
- **Cancel** has initial focus. Press Tab and then Enter or Space to allow. Pressing Esc or switching tabs closes the prompt. Approval applies only to the current request and document.
- RUB saves the approved file list and SHA-256 hashes separately in `extension-permissions` in the profile. It refuses to run or serve a file if its contents change. These checks detect modifications. They cannot establish publisher identity or package safety.
- Disabling an extension closes its popups and options pages and revokes approval. Re-enabling it or importing it from an older profile requires approval. Reload affected pages to remove code that already ran. Incognito windows disable installation and execution.

## Switching between Stable and Beta

On first launch, Beta copies registered Stable extensions to `extensions-servo/` and records new IDs and toolbar pin order separately in `extensions-servo.json`. **All imported extensions start disabled.** Enable the ones you want at `rub://extensions` and review their permissions. Extension settings and data stored in WebView2 stay in Stable.

When switching channels, tabs that displayed the previous channel’s extension pages open `rub://extensions`. After the initial import, the two lists remain independent. Installing, disabling, or removing extensions in Beta leaves Stable’s `extensions.json`, `extensions/`, activation states, and pin order unchanged. Returning to Stable does not add Beta-only extensions.

Initial import allows up to 256 registered entries, 16,384 files and folders combined, and 256 MiB. Each package can contain up to 8,192 files and folders totaling 192 MiB, with a 48 MiB limit per file. RUB skips packages with invalid paths, links, or excessive sizes or counts. Check the source before installing any missing extension separately in Beta.

## Supported features

| Feature | Behavior |
| --- | --- |
| Toolbar | Opens the `default_popup` specified by a pinned extension’s `action`, `browser_action`, or `page_action`. |
| Options and new tabs | Opens packaged HTML specified by `options_ui.page`, `options_page`, or `chrome_url_overrides.newtab`. The most recently installed enabled extension takes precedence for new tabs. |
| Extension pages | Each installation has its own origin. Keep resources inside the package and place JavaScript in separate files. Network requests, arbitrary file access, browser commands, and background service workers are unavailable. |
| Core APIs | The top-level extension document exposes `chrome` and `browser` with `runtime.id`, `getURL`, `getManifest`, `openOptionsPage`, `extension.getURL`, `i18n.getMessage`, and `getUILanguage`. `openOptionsPage` opens options in the current extension view. |
| Storage | Declaring `storage` enables `storage.local` through per-origin web storage, limited to 1 MiB of JSON. Supports promises, callbacks, `get`, `set`, `remove`, `clear`, `getBytesInUse`, `getKeys`, and `storage.onChanged`. No cross-device synchronization. |
| Site scripts | RUB applies `content_scripts` only to regular top-level HTTP(S) documents and checks `matches` and `exclude_matches` against the path and query. Scripts run in the page’s JavaScript environment and may be blocked by its security policy. Pages cannot use extension-only APIs or storage. |

Reinstalling a removed extension allocates new storage. Old web storage may persist until you clear site data. Disabling and re-enabling an extension preserves its settings.

Site rules require a host. Patterns under a registrable domain such as `https://*.example.org/*` are supported. RUB rejects `<all_urls>`, `*://*/*`, entire public suffixes, and separate `host_permissions` grants. Rules never apply to internal RUB addresses. RUB skips rules with unsupported exclusions, `include_globs`, `exclude_globs`, or explicit isolated execution requirements.

RUB applies CSS and `document_start` when Servo first reports processing the document head. Site scripts may already have run. `document_end` runs at DOMContentLoaded or on an already ready document. The default `document_idle` runs when loading finishes. Frames, background events, dynamic script registration, and APIs controlling tabs, downloads, or messaging are unsupported.

## Verification

Use Node to check security boundaries and storage APIs. Run the Linux integration test against the RUB executable with Xvfb, xauth, and xdotool. It uses a dedicated display, temporary profile, and local HTTP server. After a binary change or on a slow UI, wait for the build to finish and retry with `--settle 5`.

```sh
node --test tests/extensions/api.cjs
cargo test extensions::
python3 tests/extensions/integration.py target/debug/rub
```

For a manual check, select the `tests/extensions/fixture` folder in a clean test profile. Press Esc at the first prompt and confirm the list stays empty. Select the folder again, approve and pin the extension, then open its popup and check the visit count. Open a new tab with Ctrl+T and reopen the popup. The new tab count should increase too. Check that the counts survive a restart and that disabling the extension returns open extension tabs to the manager.
