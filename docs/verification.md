# RUB v0.5.0-beta.2 release verification

The [public release](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.2) fixes missing Korean text on Windows and Linux. [The rendering checks](compatibility.md#v050-beta2--korean-text) explain how we reproduced the boxes and compared each Hangul syllable with a reference. [The offline test](device/README.md#check-korean-text) lets users check another device.

## Packages

The [Windows](https://github.com/cailet0422/RUB/actions/runs/50587920278) and [Linux](https://github.com/cailet0422/RUB/actions/runs/50587920226) jobs built the executables from [4e07469](https://github.com/cailet0422/RUB/tree/4e0746933ff073576390d6ed7ea30b2dc8984d13). The [tagged source](https://github.com/cailet0422/RUB/tree/013abb0a2dfc918b7aff5fb74856383609721e24) adds tests, documentation, measurements and the Linux packaging changes needed to ship the offline checks. The [packaging job](https://github.com/cailet0422/RUB/actions/runs/50594179401) verified that the engine, application and bundled licenses were unchanged. It reused the tested binaries. We checked all eight [published files](https://github.com/cailet0422/RUB/actions/runs/50594791367) against their expected sizes and SHA-256 digests.

| File | SHA-256 |
|---|---|
| Windows installer and update executable | `bc064b657b5b6ba8687bb301b20801c242e3bf7269e5af862a60385ecadb2b5d` |
| Linux executable | `f381deabb927435668b1e62c51af9e55a3cda93f82eaf33bacc1fa3c33060112` |

## Upgrades with the public feed

Each check used a temporary profile, the actual released binaries and the public GitHub release feed. The update tests used no version overrides. Stable remained at v0.4.8 when this beta was published.

| Path | Windows x64 | Linux x64 |
|---|---|---|
| Beta.1 to beta.2 | [Automatic download, replacement on exit and restart](https://github.com/cailet0422/RUB/actions/runs/50594907788) with the Korean user locale | Same steps with no installed Korean families visible to RUB |
| Stable v0.4.8 to beta.2 and back | [Selected each channel, downloaded and restarted](https://github.com/cailet0422/RUB/actions/runs/50594907846) | Selected each channel, downloaded and restarted |
| Additional checks | [Per-user setup, uninstall and portable archive](https://github.com/cailet0422/RUB/actions/runs/50594440091) and automatic v0.4.7 to v0.4.8 update | Stayed on v0.4.8 with automatic updates enabled and retained the same executable after cancelling a staged switch |

The update checks compared executable hashes and selected channels and checked a Korean bookmark title, history, download labels, browser preferences and the active tab. Cookies and site data remain separate between engines. Save your work before restarting. Use the package manager for Debian installations.

## Offline check on Linux

We downloaded the [published test file](https://github.com/cailet0422/RUB/raw/refs/tags/v0.5.0-beta.2/docs/device/RUB-Hangul.html), saved it in a folder with a Korean name and ran it from disk in beta.2. All 11,172 syllables produced distinct, nonempty shapes. A Korean phrase pasted into the editable field and the address bar survived copying back character for character. The same page reopened on session restore. This exercises the GTK clipboard on X11. Keyboard composition with an input method was outside this check.

We also found a separate problem when a local path contains a literal `#`. The [device guide](device/README.md#check-korean-text) explains the workaround for the release. A follow-up change on the development branch distinguishes local names from URLs. We repeated the offline check with that build using `#` in the directory name and `#`, `%` and `?` in the filename, with and without Korean fonts installed.

The [standards log](benchmarks/standards/README.md), [memory measurements](memory.md) and [playback results](media.md) describe the workloads and their limitations. The hosted runners use virtual graphics devices. Hardware video acceleration depends on the codec profile and the physical device.
