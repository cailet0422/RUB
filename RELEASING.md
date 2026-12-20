# Publishing RUB

## Documentation

Use English for new and updated READMEs, user guides, packaging instructions, test documentation and benchmark reports. Match English menu and button names to the application. Keep localized product strings and test inputs in their original languages.

## Releases

Write GitHub release titles and release notes in English, starting with v0.5.0-beta.1. Keep the update instructions near the top. Use the labels in `ui/shared/i18n.js` and describe important compatibility limits, profile changes and how to switch back.

| Channel | Tag | GitHub release | Windows updater | Linux updater |
| --- | --- | --- | --- | --- |
| Stable | `vX.Y.Z` | Latest stable | `rub.exe` | `rub-linux-x64` |
| Beta | `vX.Y.Z-beta.N` | Pre-release, keep Latest on Stable | `rub-beta.exe` | `rub-beta-linux-x64` |

Match the version in `Cargo.toml` to the tag without its leading `v`. For a beta, use the verified commit from `rust-webview`. Check the setup and portable downloads, the updater binaries and the SHA-256 sums against the build artifacts. After publishing, check both release feeds and the stable-to-beta round trip in a temporary profile.

In the English interface, the channel selector is under **Settings → Updates & default browser → Update channel**. Switching from Stable requires **Download Beta** and **Restart in Beta**. The return path uses **Download Stable** and **Restart in Stable**.
