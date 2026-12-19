#!/usr/bin/env python3
"""Linux integration fixture for the standalone launcher. No browser or GST required."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def wait_for(path):
    deadline = time.monotonic() + 12
    while not path.is_file():
        if time.monotonic() >= deadline:
            raise TimeoutError(path)
        time.sleep(0.025)


def fixture_engine():
    """Runs from inside a real overlay as rub-engine.exe."""
    here = Path(sys.argv[0]).resolve().parent
    exe = Path(os.environ["RUB_BUNDLE_EXE"])
    check = Path(os.environ["RUB_TEST_OUTPUT"])
    assert exe.is_absolute() and exe.is_file()
    assert here.parent == Path(os.environ["LOCALAPPDATA"]) / "RUB-runtime"
    assert len(here.name) == 64
    assert os.environ["RUB_USER_PATH"] == os.environ["RUB_TEST_ORIGINAL_PATH"]
    assert "not-a-plugin-directory" not in os.environ["PATH"]
    for suffix in ("", "_1_0"):
        assert "GST_PLUGIN_PATH" + suffix not in os.environ
        assert Path(os.environ["GST_PLUGIN_SYSTEM_PATH" + suffix]) == here / "plugins"
        assert Path(os.environ["GST_PLUGIN_SCANNER" + suffix]) == here / "gst-plugin-scanner.exe"
        assert Path(os.environ["GST_REGISTRY" + suffix]) == here.with_suffix(".registry.bin")
    metadata = {"args": sys.argv[1:], "outer": str(exe), "cache": str(here)}
    if sys.argv[1:2] == ["--rub-update-probe"]:
        return 73 if sys.argv[2:] == ["0.5.0-beta.1"] else 1
    if sys.argv[1:2] == ["--backup-restart"]:
        # The updater intentionally clears RUB_BUNDLE_EXE before launching a replacement.
        env = dict(os.environ)
        del env["RUB_BUNDLE_EXE"]
        return subprocess.run([exe, "--media-info", "nested"], env=env, timeout=10).returncode
    if sys.argv[1:2] == ["--media-info"]:
        check.write_text(json.dumps(metadata))
        return 0
    if sys.argv[1:2] == ["--test-gui"]:
        ready, release, finished = map(Path, sys.argv[2:])
        ready.write_text(str(here))
        wait_for(release)
        finished.write_text((here / "NOTICE.txt").read_text())
        return 0
    return 42


def test_launcher(work):
    project = Path(__file__).resolve().parents[1]
    target, stage = work / "target", work / "stage"
    (stage / "plugins").mkdir(parents=True)
    shutil.copyfile(__file__, stage / "rub-engine.exe")
    for path in ("gst-plugin-scanner.exe", "libEGL.dll", "libGLESv2.dll", "plugins/gstapp.dll"):
        (stage / path).write_text("fixture " + path)
    cargo = ["cargo", "build", "--locked", "--release", "--manifest-path",
             project / "Cargo.toml", "--target-dir", target]
    build = dict(os.environ)
    build.pop("RUB_LAUNCHER_MANIFEST", None)
    subprocess.run([*cargo, "--features", "pack", "--bin", "rub-pack"], env=build, check=True)

    def bundle(name):
        (stage / "NOTICE.txt").write_text(name)
        archive, index = work / (name + ".zst"), work / (name + ".txt")
        subprocess.run([target / "release/rub-pack", stage, archive, index], check=True)
        subprocess.run([*cargo, "--bin", "rub-launcher"], check=True,
                       env=dict(build, RUB_LAUNCHER_MANIFEST=str(index)))
        app = work / name
        app.write_bytes((target / "release/rub-launcher").read_bytes() + archive.read_bytes())
        app.chmod(0o700)
        return app

    app, replacement = bundle("RUB 이전.exe"), bundle("RUB 새 버전.exe")
    profile, output = work / "Profile 한글", work / "output.json"
    profile.mkdir()
    original = os.environ["PATH"] + ":/not-a-plugin-directory"
    env = dict(os.environ, LOCALAPPDATA=str(profile), RUB_TEST_OUTPUT=str(output),
               RUB_TEST_ORIGINAL_PATH=original, PATH=original, GST_PLUGIN_PATH="/unexpected",
               GST_PLUGIN_PATH_1_0="/unexpected", GST_PLUGIN_SCANNER="/unexpected")
    env.pop("RUB_USER_PATH", None)

    def run(*args, expected=0):
        result = subprocess.run([app, *args], env=env, timeout=5)
        assert result.returncode == expected, (args, result.returncode)

    run("--rub-update-probe", "0.5.0-beta.1", expected=73)
    run("--rub-update-probe", "0.4.7", expected=1)
    args = ["--media-info", "이름 with spaces", 'quote"slash\\', "", "--single-argument", "--install"]
    run(*args)
    first = json.loads(output.read_text())
    assert first["args"] == args and first["outer"] == str(app)
    run("--backup-restart")
    nested = json.loads(output.read_text())
    assert nested["args"] == ["--media-info", "nested"] and nested["cache"] == first["cache"]
    run("--uninstall", expected=42)
    setup = work / "RUB-Setup.exe"
    shutil.copy2(app, setup)
    assert subprocess.run([setup], env=env, timeout=5).returncode == 42

    ready, release, done = (work / name for name in ("ready", "release", "done"))
    run("--test-gui", ready, release, done)
    wait_for(ready)
    try:
        os.replace(replacement, app)
        run("--media-info")
        updated = json.loads(output.read_text())
        assert updated["outer"] == first["outer"]
        assert updated["cache"] != first["cache"] == ready.read_text()
    finally:
        release.touch()
    wait_for(done)
    assert done.read_text() == app.name
    print("Passed launcher argument, status, isolation, restart and concurrent replacement checks.")


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "rub-engine.exe":
        sys.exit(fixture_engine())
    if not sys.platform.startswith("linux"):
        sys.exit("This fixture uses a Linux shebang engine.")
    with tempfile.TemporaryDirectory(prefix="rub-launcher-") as folder:
        test_launcher(Path(folder))
