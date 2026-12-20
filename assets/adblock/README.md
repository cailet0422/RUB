# Bundled ad-filter data

RUB bundles unmodified, gzip-compressed lists from the EasyList authors under [CC BY-SA 3.0](LICENSE-CC-BY-SA-3.0.txt). [Upstream licensing](https://easylist.to/pages/licence.html).

- [EasyList](https://easylist.to/easylist/easylist.txt), version 202612020714 at [9e73b1a](https://github.com/easylist/easylist/tree/9e73b1a372253039cc0f36ea8d5b58cb3f7d3881).
- [EasyPrivacy](https://easylist.to/easylist/easyprivacy.txt), version 202612020720 at [bf9967b](https://github.com/easylist/easylist/tree/bf9967ba2871f6fb1cee41279868fda2b0b866f2).

On Windows, [adblock-rust 0.13.6](https://github.com/brave/adblock-rust/tree/v0.13.6) matches network requests and cosmetic selectors, including class and ID rules for dynamically inserted elements. The engine is distributed under [MPL 2.0](LICENSE-MPL-2.0.txt).

When ad blocking is enabled, Windows builds check both upstream lists in the background once a day. RUB uses the bundled lists on first use and keeps the active lists if a download or validation fails. Open the address bar shield to check for updates or restore the previous pair. After a restore, automatic updates pause until the next successful manual update.

RUB’s rules for Korean sites and its YouTube player filters ship with the browser.
