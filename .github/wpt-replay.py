"""Replay the same static WPT set and body digests on a disposable Windows runner."""
from pathlib import Path
from hashlib import sha256
import hashlib
import json
import os
import re
import sqlite3
import sys
import tarfile
import zipfile

REVISION = "985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d"
FOLDERS = set(("css html dom svg mathml encoding resources images fonts webstorage "
               "custom-elements web-animations shadow-dom quirks url").split())
EXT = set(("html htm js mjs xhtml xml css json svg svgz woff woff2 otf jpg jpeg gif "
           "png webp ttf txt ico avif apng").split())
EXTRA = {
    "common/blank.html", "loading/resources/dummy.js", "media/poster.png",
    "media/sound_5.oga", "media/video.webm", "media/white.mp4",
    "css/css-fonts/variations/resources/ahem.ttc", "encoding/resources/json-charset.py",
    "html/semantics/embedded-content/the-img-element/404-response-with-actual-image-data.py",
    "html/semantics/text-level-semantics/the-a-element/a-download-404.py",
    "html/syntax/charset/resources/bogus-charset-http-valid-meta.py",
    "html/syntax/charset/resources/bogus-charset-http.py",
}
BODIES = {
    "xhtml": (78856, "1276afb900e221e9e84d5dabaf2320e93d57133786c447addb2f7debeb90b477"),
    False: (65662, "0c55b510554679a4e10d544630488b54fbf1e6320595e519340a809d78e14c91"),
    True: (65686, "3457dbf5daf2aad9bcce88b0ebd52038395febe712f6c0ea32fd496d764e5e10"),
}
SUITES = {
    "xhtml": (9019, "4b20590192e5f9ff15dc57671212bf86c498893c6bc02fca683d9394008d9292"),
    "cases": (6596, "0dbe0d06a7f96fee6f83caca135020509a184c653080aee360538266b40e2772"),
    "typed": (355, "c21d88914c7322cc2562736169fe29148fe18855343c7d6f08427285d6018632"),
    "extra-ref": (9150, "294df26d0c272393d2b86e52f77533ed351cc98c31c92a0800bc2092fd6029f3"),
    "extra-script": (4891, "6900639d847cd1af79caa564ca5d00fd3c6a573682093eb42a35a3a4965f9fd2"),
}


FOCUS = {
    "cases": (511, "56951d70a96b1a287986224f89b34b6f1d3924864c886773a9246e72b85a3da4"),
    "typed": (23, "e4b0ef5389be10dad7203d92fcebc5be3d90c36acf95db249875baa7d723035f"),
    "extra-script": (525, "901423a4282cf723bc7b5526a70a99324da9398654edeaf1a6ff48e2fac3e16d"),
    "extra-ref": (820, "fb251388566d9bc60b54a41383aadf867c1f5ec3171c09cb304c9a1554c7e71b"),
    "xhtml": (207, "7dbabe659eb77c12cc31e87f558624900f640e6bd3e2f87ed2387f0157ca638c"),
}


def allowed(path, size, plus):
    if plus == "xhtml" and size < 900000 and path.startswith(("css/", "dom/")) and path.endswith(".xht"):
        return True
    if size < 900000 and path.partition("/")[0] in FOLDERS and path.rsplit(".", 1)[-1] in EXT:
        return True
    return size < 2**21 and (path in EXTRA or (
        plus and re.fullmatch(r"media/[-a-zA-Z0-9_.]+\.(png|mp4|webm|oga)", path)))


def fingerprint(db):
    h = sha256()
    count = 0
    for name, body in db.execute("SELECT path,body FROM files ORDER BY path"):
        h.update(name.encode("utf8") + b"\0" + sha256(body).digest())
        count += 1
    return count, h.hexdigest()


def pack():
    """Keep a single, verified data-only snapshot for all jobs."""
    prefix = f"wpt-{REVISION}/"
    checks = {group: {} for group in BODIES}
    with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as tar, \
            tarfile.open("wpt.tar.gz", "w:gz", compresslevel=3) as out:
        for item in tar:
            if not item.isfile() or not item.name.startswith(prefix):
                continue
            name = item.name[len(prefix):]
            if not allowed(name, item.size, "xhtml"):
                continue
            import io
            body = tar.extractfile(item).read()
            digest = sha256(body).digest()
            for group in checks:
                if allowed(name, item.size, group):
                    checks[group][name] = digest
            out.addfile(item, io.BytesIO(body))
    for plus, files in checks.items():
        h = sha256()
        for name in sorted(files):
            h.update(name.encode("utf8") + b"\0" + files[name])
        actual = len(files), h.hexdigest()
        print("Packed WPT files", actual)
        if actual != BODIES[plus]:
            raise ValueError("WPT source snapshot mismatch")


def prepare(archive, store, plus):
    prefix = f"wpt-{REVISION}/"
    with sqlite3.connect(store) as db:
        db.execute("CREATE TABLE files(path TEXT PRIMARY KEY,body BLOB NOT NULL)")
        # Never extract archive paths to the filesystem or execute WPT server scripts.
        with tarfile.open(archive, "r|gz") as tar:
            for item in tar:
                if not item.isfile() or not item.name.startswith(prefix):
                    continue
                name = item.name[len(prefix):]
                if not allowed(name, item.size, plus):
                    continue
                body = tar.extractfile(item).read()
                db.execute("INSERT INTO files VALUES(?,?)", (name, body))
        actual = fingerprint(db)
        print("Verified WPT files and content fingerprint", actual, flush=True)
        if actual != BODIES[plus]:
            raise ValueError("Different WPT input files")
    db.close()


def run(suites):
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Requires a hosted Windows runner")
    root = Path("source/tests/compat").resolve(strict=True)
    sys.path.insert(0, str(root))
    sys.path.insert(0, str(root / "wpt"))
    import windows_desktop
    import run as driver

    assert driver.REVISION == REVISION
    assert all(n in SUITES for n in suites)
    plus = "xhtml" if suites == ["xhtml"] else "cases" not in suites
    assert plus or suites == ["cases"]
    store = Path(os.environ["RUNNER_TEMP"]) / f"verified-{suites[0]}.sqlite"
    prepare(store.with_name("wpt.tar.gz"), store, plus)
    chrome = bool(os.environ.get("CFT_BINARY_SHA"))
    exe = Path("beta/rub-beta.exe")
    if chrome:
        # The hosted runner's workspace and per-user temporary folders
        # block sandboxed children from reading Chrome. Install just the
        # verified application under a unique native application directory.
        # Inherit its standard ACLs, keeping the Chromium sandbox enabled.
        import shutil
        import uuid
        install = Path(os.environ["ProgramFiles"]) / ("RUB-CFT-" + uuid.uuid4().hex)
        exe = shutil.copytree("chrome-win64", install) / "chrome.exe"
    with exe.open("rb") as stream:
        expected = hashlib.file_digest(stream, "sha256").hexdigest()
    if expected != os.environ["CFT_BINARY_SHA" if chrome else "RUB_BINARY_SHA"]:
        raise ValueError("Unexpected build")

    # Normalize the Windows window-closed message for the same interruption
    # handling as on X11. The driver records that page and starts a new profile.
    alive = windows_desktop.Browser.alive
    def check_alive(browser):
        try:
            return alive(browser)
        except RuntimeError as error:
            if str(error) != "Test window closed":
                raise
            raise RuntimeError("Browser exited unexpectedly (closed test window)") from error
    windows_desktop.Browser.alive = check_alive

    if chrome:
        import harness
        chromium_options = harness.chromium_options
        launch = windows_desktop.jobs.launch
        def hosted_launch(job, binary, args, env, directory):
            # Use the actual local profile root for the Windows runtime.
            # Chrome still gets a new temporary --user-data-dir per batch.
            env["LOCALAPPDATA"] = os.environ["LOCALAPPDATA"]
            return launch(job, binary, args, env, str(binary.parent))
        windows_desktop.jobs.launch = hosted_launch
        def hosted_chrome(profile, url):
            args = chromium_options(profile, url)
            # The runner is a virtual desktop. Keep rAF ticking when the
            # Windows desktop compositor marks the app window as occluded.
            flags = [a + ",CalculateNativeWinOcclusion" if a.startswith("--disable-features=") else a
                     for a in args[:-1] if not a.startswith("--window-size=")]
            return flags + ["--disable-backgrounding-occluded-windows", "--disable-search-engine-choice-screen",
                            "--window-size=1300,900",
                            "--no-proxy-server", args[-1]]
        harness.chromium_options = hosted_chrome

    with windows_desktop.fit_hosted_desktop():
        for name in suites:
            report = Path("reports") / (name + ".json")
            sys.argv = ["run.py", str(exe), "--root", str(store), "--suite",
                        str(root / "wpt" / (name + ".txt")), "--json", str(report),
                        "--batch-size", "128", "--continue-on-error"]
            expected_suite = SUITES[name]
            if os.getenv("RUB_WPT_FOCUS") == "fonts":
                sys.argv.extend(["--match", "font|svg|korean|hangul"])
                expected_suite = FOCUS[name]
            if chrome:
                sys.argv.append("--chromium")
            if name in ("cases", "extra-ref", "xhtml"):
                captures = Path("pairs") / name
                sys.argv.extend(["--save", str(captures)])
            try:
                driver.main()
            except SystemExit as error:
                if error.code != 2 or not report.is_file():
                    raise
            data = json.loads(report.read_text(encoding="utf8"))
            assert data["complete"] and data["binarySha256"] == expected
            assert data["engine"] == ("chromium" if chrome else "rub")
            if chrome and "Chrome/159." not in data["window"]["userAgent"]:
                raise ValueError("Wrong Chrome milestone")
            assert (len(data["cases"]), data["suiteSha256"]) == expected_suite
            assert data["wpt"] == REVISION and data["capture"] == "marked-pair-80ms-v4"
            print(name, data["summary"], flush=True)
            if name in ("cases", "extra-ref", "xhtml"):
                # Keep only the WPT rectangles whose hashes are in the JSON.
                # No full-desktop or stalled-capture images are published.
                from PIL import Image
                with zipfile.ZipFile(report.with_suffix(".zip"), "w") as pairs:
                    for index, row in enumerate(data["cases"]):
                        info = row["result"]
                        if info["type"] != "visual" or info["ok"]:
                            continue
                        filename = re.sub(r"[^a-zA-Z0-9_.-]", "_", row["path"])[-144:] + ".png"
                        source = captures / filename
                        with Image.open(source) as image:
                            assert image.mode == "RGB" and image.size == (1024, 420)
                            actual = [sha256(image.crop((x, 0, x + 512, 420)).tobytes()).hexdigest()
                                      for x in (0, 512)]
                            assert actual == info["hashes"]
                        pairs.write(source, f"{index}.png")


if __name__ == "__main__":
    if sys.argv[1:] == ["--pack"]:
        pack()
    elif len(sys.argv) == 3 and sys.argv[1] == "--group":
        groups = {"xhtml": ["xhtml"], "cases": ["cases"], "visual": ["extra-ref"], "script": ["typed", "extra-script"]}
        run(groups[sys.argv[2]])
    else:
        raise SystemExit("Expected --pack or --group cases|visual|script|xhtml")
