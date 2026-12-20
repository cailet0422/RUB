#!/usr/bin/env python3
"""Linux RUB memory comparison using an isolated profile, Xvfb and a local site.

Run this same script, once per binary, on the same machine. The measurements
include the browser's entire descendant process tree. PSS apportions shared
memory, whereas summed RSS counts mappings shared by multiple processes again.
"""
import argparse
import collections
import contextlib
import http.server
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time

COUNTS = (1, 5, 20)
ARTICLES = 100


def document(number):
    rows = "".join(
        f"<article><h2>Section {number}.{i}</h2>"
        f"<p>A local document with text, styles and links. 페이지 {number}의 항목 {i}입니다.</p>"
        f'<a href="#row{i}" id="row{i}">Read more</a></article>'
        for i in range(ARTICLES)
    )
    return f"""<!doctype html><meta charset="utf-8">
    <title>RUB memory test {number}</title>
    <style>body{{font:17px sans-serif;max-width:54rem;margin:3rem auto}}
    article{{padding:16px;background:#e8f2ff;border-radius:10px;margin:8px}}
    article:nth-child(2n){{background:#f2f3f4}} h2{{font-size:1.4rem}}</style>
    <h1>Local page {number}</h1>{rows}
    <script>addEventListener("load", () => fetch("/ready/{number}"))</script>""".encode()


class Site(http.server.BaseHTTPRequestHandler):
    ready = collections.Counter()

    def log_message(self, *args):
        pass

    def do_GET(self):
        prefix, _, suffix = self.path.rpartition("/")
        if prefix not in ("/page", "/ready") or not suffix.isdecimal() or len(suffix) > 2:
            self.send_error(404)
            return
        n = int(suffix)
        if prefix == "/ready":
            Site.ready[n] += 1
            payload = b"ok"
        else:
            payload = document(n)
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(payload)


def parent_links(proc_root):
    # /task/*/children depends on CONFIG_CHECKPOINT_RESTORE. Only process
    # leaders occur in a directory listing of /proc, so threads aren't counted.
    links = collections.defaultdict(list)
    for entry in proc_root.iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            # A Linux comm can include whitespace, right parentheses and
            # arbitrary bytes. The following fields are state and parent PID.
            fields = (entry / "stat").read_bytes().rsplit(b") ", 1)[1].split()
        except (FileNotFoundError, ProcessLookupError):
            continue
        links[int(fields[1])].append(int(entry.name))
    return links


def memory_kib(pid, proc_root=Path("/proc")):
    """Walk children of *all* threads, including WebKit's subprocesses."""
    seen, queue = set(), [pid]
    links = None if (proc_root / f"{pid}/task/{pid}/children").exists() else parent_links(proc_root)
    pss = rss = 0
    while queue:
        current = queue.pop()
        if current in seen:
            continue
        proc = proc_root / str(current)
        try:
            values = {}
            for line in (proc / "smaps_rollup").read_text().splitlines():
                if line.startswith(("Pss:", "Rss:")):
                    name, kb, _ = line.split()
                    values[name] = int(kb)
            if links is not None:
                queue.extend(links[current])
            else:
                for children in (proc / "task").glob("*/children"):
                    try:
                        queue.extend(map(int, children.read_text().split()))
                    except (ProcessLookupError, FileNotFoundError):
                        pass
        except PermissionError as err:
            raise RuntimeError(f"Cannot read memory for process {current}: {err}") from err
        except (ProcessLookupError, FileNotFoundError):
            if current == pid:
                raise
            continue
        if not values:
            continue
        seen.add(current)
        pss += values["Pss:"]
        rss += values["Rss:"]
    if not seen:
        raise RuntimeError("Cannot read process memory from /proc")
    return pss, rss, len(seen)


def wait_until(test, message, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if result := test():
            return result
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for {message}")


class Browser:
    def __init__(self, args, profile, url):
        self.args, self.profile, self.url = args, profile, url
        self.samples = []
        self.executable = self.args.binary.stat()
        self.env = dict(os.environ, RUB_DATA_DIR=str(profile), HOME=str(profile),
                        XDG_RUNTIME_DIR=str(profile), XDG_CACHE_HOME=str(profile / "cache"),
                        XDG_CONFIG_HOME=str(profile / "config"), XDG_DATA_HOME=str(profile / "data"),
                        LIBGL_ALWAYS_SOFTWARE="1", GDK_BACKEND="x11", NO_PROXY="localhost,127.0.0.1")
        self.env.pop("WAYLAND_DISPLAY", None)
        self.env.pop("RUB_UI_DIR", None)
        self.settings = dict(language="en", auto_update=False, ad_blocking=False, search_suggest=False,
                             proxy_mode="direct", tab_sleep_on_pressure=False, tab_sleep_minutes=1,
                             tab_discard_minutes=2, hw_accel=not args.software)
        (profile / "settings.json").write_text(json.dumps(self.settings))
        self.start = time.monotonic()

    def check_binary(self):
        current = self.args.binary.stat()
        if not os.path.samestat(self.executable, current) or (
            self.executable.st_size, self.executable.st_mtime_ns
        ) != (current.st_size, current.st_mtime_ns):
            raise RuntimeError("RUB executable changed during measurement; rerun with a single unchanged build")

    @contextlib.contextmanager
    def running(self, *targets):
        self.check_binary()
        with tempfile.TemporaryFile() as log:
            self.process = subprocess.Popen([self.args.binary, *targets], env=self.env, stdout=log, stderr=log)
            try:
                self.window = wait_until(self.window_id, "one visible RUB window")
                yield
                self.key("ctrl+shift+w")
                if self.process.wait(timeout=30):
                    raise RuntimeError(f"RUB exited with status {self.process.returncode}")
            except BaseException:
                if self.process.poll() is None:
                    self.process.terminate()
                    try:
                        self.process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        self.process.kill()
                        self.process.wait()
                log.seek(0)
                print(log.read()[-4000:].decode(errors="replace"), file=sys.stderr)
                raise

    def alive(self):
        if self.process.poll() is not None:
            raise RuntimeError(f"Browser exited unexpectedly ({self.process.returncode})")
        return True

    def window_id(self):
        self.alive()
        result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(self.process.pid)],
                                capture_output=True, text=True, timeout=3)
        ids = result.stdout.split()
        return ids[0] if ids else None

    def key(self, shortcut):
        self.alive()
        subprocess.run(["xdotool", "windowfocus", "--sync", self.window, "key", "--clearmodifiers", shortcut],
                       check=True, timeout=5)

    def sample(self, phase):
        time.sleep(self.args.settle)
        readings = []
        for _ in range(5):
            self.alive()
            readings.append(memory_kib(self.process.pid))
            time.sleep(0.25)
        pss, rss, count = map(statistics.median, zip(*readings))
        data = dict(phase=phase, elapsed_s=round(time.monotonic() - self.start, 1), processes=count,
                    pss_mib=round(pss / 1024, 1), rss_mib=round(rss / 1024, 1), load_events=sum(Site.ready.values()))
        self.samples.append(data)
        print(json.dumps(data), file=sys.stderr, flush=True)

    def open_pages(self, first, last):
        self.check_binary()
        expected = {i: Site.ready[i] + 1 for i in range(first, last + 1)}
        # RUB's regular single-instance command line forwards the URLs to
        # the existing window and then exits.
        subprocess.run([self.args.binary, *(self.url(i) for i in expected)], env=self.env,
                       check=True, stdout=subprocess.DEVNULL, timeout=20)
        wait_until(lambda: self.alive() and all(Site.ready[i] >= n for i, n in expected.items()),
                   f"page load events {first} to {last}")

    def close_tabs(self, count):
        def closed_count():
            try:
                return len(json.loads((self.profile / "recently-closed.json").read_text()))
            except (FileNotFoundError, json.JSONDecodeError):
                return 0

        for i in range(count):
            self.key("ctrl+w")
            wait_until(lambda: self.alive() and closed_count() == i + 1, f"tab close {i + 1}", timeout=5)

    def benchmark(self):
        total = COUNTS[-1]
        with self.running(self.url(1)):
            wait_until(lambda: self.alive() and Site.ready[1], "first load")
            self.sample("1_tab")
            for previous, count in zip(COUNTS, COUNTS[1:]):
                self.open_pages(previous + 1, count)
                self.sample(f"{count}_tabs")
            self.close_tabs(total - 1)
            self.sample("1_after_close")
            self.open_pages(2, total)
            last_load = time.monotonic()
            self.sample(f"{total}_reopened")
            if not self.args.quick:
                # Tab policy runs every 30 s. Allow an entire polling
                # period after the youngest tab passes each threshold.
                for due, stage in [(94, "after_sleep_timer"), (154, "after_discard_timer")]:
                    time.sleep(max(0, last_load + due - time.monotonic()))
                    self.sample(stage)
                initial_loads = Site.ready[1]
                self.key("ctrl+1")
                wait_until(lambda: self.alive() and Site.ready[1] > initial_loads,
                           "discarded first tab to reload", timeout=12)
                self.sample("reactivated_first")
        saved = json.loads((self.profile / "session.json").read_text())["windows"]
        if len(saved) != 1 or {t["url"] for t in saved[0]["tabs"]} != {self.url(i) for i in range(1, total + 1)}:
            raise RuntimeError("Saved session does not contain the expected page set")
        before = Site.ready.copy()
        with self.running("--restore"):
            wait_until(lambda: self.alive() and sum(Site.ready.values()) > sum(before.values()), "restored page")
            self.sample("session_restored")
            restored = Site.ready - before
        return dict(binary=str(self.args.binary), platform=platform.platform(), x11="Xvfb 1400x900x24",
                    renderer_env="LIBGL_ALWAYS_SOFTWARE=1", settings=self.settings, quick=self.args.quick,
                    articles_per_page=ARTICLES, settle_s=self.args.settle, samples=self.samples,
                    restored_page_loads=dict(restored))


def isolated_display(parser):
    if not sys.platform.startswith("linux") or not all(shutil.which(tool) for tool in ("xvfb-run", "xdotool", "xauth")):
        parser.error("Linux, xvfb-run, xauth and xdotool are required")
    # Isolate keyboard shortcuts from any real desktop. Do not reuse DISPLAY.
    if os.environ.get("RUB_TEST_XVFB_PID") != str(os.getppid()):
        # During batched WPT replays the next engine can open DISPLAY while
        # the last client's disconnect is resetting Xvfb. Keep one server
        # for this isolated run. xvfb-run still tears it down at exit.
        os.execvp("xvfb-run", ["xvfb-run", "-a", "-s", "-noreset -screen 0 1400x900x24",
                                "env", f"RUB_TEST_XVFB_PID={os.getpid()}", sys.executable, *sys.argv])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="RUB executable to test")
    parser.add_argument("--quick", action="store_true", help="omit the 154 second idle-policy check")
    parser.add_argument("--software", action="store_true", help="disable hw_accel in RUB settings")
    parser.add_argument("--settle", type=float, default=3, help="seconds to settle before each median of five samples")
    args = parser.parse_args()
    args.binary = args.binary.resolve(strict=True)
    isolated_display(parser)
    with tempfile.TemporaryDirectory(prefix="rub-memory-") as directory:
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()

            def url(n):
                return f"http://127.0.0.1:{server.server_port}/page/{n}"

            try:
                report = Browser(args, Path(directory), url).benchmark()
                print(json.dumps(report, indent=2))
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    main()
