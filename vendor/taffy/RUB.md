# Taffy 0.16.1 in RUB

Source files, examples, the normalized manifest and README come from the
published [crates.io archive](https://crates.io/api/v1/crates/taffy/0.16.1/download).
The archive SHA-256 is
`0540afe6467b1fe9ac55f748212d517f3ae349e77c00aaafb3e57095576c2c8b`.
The package excludes its license file. [LICENSE](LICENSE) is the MIT license
from [upstream revision d0ab9cf](https://github.com/DioxusLabs/taffy/blob/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE),
the revision identified by the crate's VCS metadata.

The RUB integration adds an opt-in callback for grid containers to share
resolved track lengths with nested grids. The default implementation has
no effect for other users of Taffy. See the compatibility checks under
`tests/compat/layout` in RUB.
