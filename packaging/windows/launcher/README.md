# RUB Windows single-file bootstrap

Run these commands in an x64 Visual Studio 2022 developer shell with the
Windows SDK, the x64 app-local Visual C++ redistributables, Rust MSVC, and
the complete GStreamer 1.26.11 MSVC x86_64 runtime and developer packages.
Use the same profile for both scripts. Add `-DebugBuild` to both for a
debug browser. The small launcher always uses an optimized static CRT build.

```powershell
./packaging/windows/build.ps1
./packaging/windows/bundle.ps1
```

The result is `target/release/rub-beta.exe` or `target/debug/rub-beta.exe`.
A custom `CARGO_TARGET_DIR` is honored. The artifact can be renamed to
`rub.exe` or `RUB-Setup.exe` without changing any embedded data.
The packer takes the browser, its matching ANGLE DLLs, app-local Visual
C++ runtime files, the GStreamer set in `gstreamer-runtime.txt`, scanner,
notices and licenses. It produces a single Zstandard stream. The script
builds a fresh launcher with the file index, archive size and SHA-256 hashes
embedded in the executable, then appends the stream. The stream must remain
the final bytes of the file. Adding a trailing certificate or other overlay
after packaging is unsupported in this version. Publish the checksum of the
finished file with the release.

Before packing, the script runs the launcher's own tests on the Windows
filesystem and stops if they fail. It then checks a cold
`--rub-update-probe <version>` for exit status 73
and a warm `--media-info --no-hw-accel` for GStreamer version and required
elements. Both run before publication with an empty private profile and
only Windows directories on PATH. Full playback tests remain separate.

## Environment

- `GSTREAMER_1_0_ROOT_MSVC_X86_64` identifies the build machine's GStreamer
  installation. The fallback is `C:\gstreamer\1.0\msvc_x86_64`.
- `VCToolsRedistDir` or `VCINSTALLDIR` identifies the Visual Studio redist
  directory. Distribution requires the appropriate redistribution rights.
  See `NOTICE.txt` for source locations, licensing and library replacement.
- `RUB_LAUNCHER_VERSION` and `RUB_LAUNCHER_MANIFEST` are build inputs set by
  the bundling script. The unbundled launcher alone has no payload.
- At launch, `LOCALAPPDATA` must point to the user's private local profile.
  `SystemRoot` must identify Windows. Neither requires administrator access.
- The engine receives `RUB_BUNDLE_EXE` as the absolute path of the original
  outer executable. Installer, shortcut, profile and updater code use that
  path. The working directory and OS argument values are preserved.
- The engine receives a private PATH containing the extracted directory,
  System32 and the Windows directory. `RUB_USER_PATH` preserves the user's
  original PATH for explicit external tool lookup across launcher restarts.
  Both forms of
  `GST_PLUGIN_SYSTEM_PATH`, `GST_PLUGIN_SCANNER` and `GST_REGISTRY`, with
  and without the `_1_0` suffix, point to the bundle's own files.
  Inherited plugin search paths and tracer overrides are removed.

## Runtime and updates

The cache is `%LOCALAPPDATA%\RUB-runtime\<SHA-256 of manifest>\`.
It is separate from browser profile data. The first launch checks the
archive before decoding, validates every file and publishes the completed
tree by renaming a private staging directory under an exclusive OS lock.
The lock is held through engine creation to protect concurrent starts.
Later launches verify existing content and reject unexpected entries,
symbolic links and junctions. Damaged known files are repaired from the
package once the engine and plugin scanner are idle. A damaged directory
is retained separately for inspection. The embedded
hashes protect against corruption. Authenticity of the outer executable
must be established by the release and update process.

Normal browsing starts `rub-engine.exe` and releases the launcher, allowing
the updater to replace the outer file while that engine is still running.
Setup, installation, uninstallation, media diagnostics, update probes and
backup helpers wait for the child and return its exit code. Different
versions have independent runtime directories. Identical payloads share a
directory between installer and installed copies.

### Windows cache retention

Successful first launches create a per-digest ownership record outside the
runtime directory. Later launches refresh its last-use time. A new runtime
publication may retire at most one old version after the engine starts.
The current and latest predecessor are retained. The candidate must have
been installed and last used at least 30 days ago.

The launcher checks the ownership record, manifest digest, exact expected
file names, lengths and SHA-256 hashes. It holds the inspected file handles
throughout removal and requests a Windows image-section check on the
executable before removing any libraries. Unexpected content, changed file
sets, links, alternate data streams, in-use files and unsupported filesystem
checks prevent automatic removal. Legacy caches without ownership records,
quarantined directories, browser data and GStreamer's separate registry
files are outside this cleanup. Skipped old versions may be removed manually
after closing all RUB processes. The original package can recreate its
runtime on the next launch.

## Development checks

```sh
cargo test --locked --features pack --manifest-path packaging/windows/launcher/Cargo.toml
```

The tests run without a browser or multimedia runtime. They cover malformed
manifests, injected paths, process arguments, plugin isolation, truncated
payloads, racing first launches, corruption repair, helper exit modes and
retention. Linux unit tests simulate file sharing with advisory locks.
The Windows tests use real NTFS handles. To test two different standalone
launchers with a Python engine fixture on Linux, run this command.

```sh
python3 -B packaging/windows/launcher/tests/launcher.py
```
