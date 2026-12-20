"""Compare packaged RUB on one Windows desktop with the Linux loopback workload.

Requires x64 Python 3.12, pywin32 and psutil. Give a stable rub.exe followed
by the packaged rub-beta.exe. Both are opened in temporary RUB_DATA_DIRs.
The only window message sent by this script is WM_CLOSE to the isolated RUB
window. No desktop keyboard focus, global process-name match or installer.
"""
import argparse
import collections
import contextlib
import ctypes
import hashlib
import http.server
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import threading
import time
import uuid

import psutil

from memory import ARTICLES, COUNTS, Site, wait_until

if os.name == "nt":
    import win32api
    import win32con
    import win32event
    import win32gui
    import win32job
    import win32process

MIB = 1024 * 1024
SETTINGS = dict(language="en", theme="light", default_asked=True, auto_update=False,
                ad_blocking=False, search_suggest=False, proxy_mode="direct", hw_accel=True,
                tab_sleep_on_pressure=False, tab_sleep_minutes=1, tab_discard_minutes=2)


class JobProcesses(ctypes.Structure):
    # JOBOBJECT_BASIC_PROCESS_ID_LIST. Fail on ERROR_MORE_DATA rather than
    # publishing a partial sum. The two DWORDs precede ULONG_PTR ProcessIdList[].
    _fields_ = [("assigned", ctypes.c_uint32), ("count", ctypes.c_uint32),
                ("pids", ctypes.c_size_t * 512)]


def members(job):
    info = JobProcesses()
    query = ctypes.WinDLL("kernel32", use_last_error=True).QueryInformationJobObject
    if not query(ctypes.c_void_p(int(job)), win32job.JobObjectBasicProcessIdList,
                 ctypes.byref(info), ctypes.sizeof(info), None):
        raise ctypes.WinError(ctypes.get_last_error())
    if info.count != info.assigned or info.count > len(info.pids):
        raise RuntimeError("Incomplete Windows job membership")
    return sorted(info.pids[:info.count])


def launch(job, binary, args, env, directory):
    # Bind before any code runs. The beta launcher exits after spawning
    # rub-engine.exe. A later walk of the launcher's children would miss it.
    process, thread, _, _ = win32process.CreateProcess(
        str(binary), subprocess.list2cmdline([str(binary), *args]), None, None, False,
        win32con.CREATE_SUSPENDED | win32con.CREATE_UNICODE_ENVIRONMENT,
        env, str(directory), win32process.STARTUPINFO())
    try:
        win32job.AssignProcessToJobObject(job, process)
        win32process.ResumeThread(thread)
    except BaseException:
        win32process.TerminateProcess(process, 1)
        raise
    finally:
        thread.Close()
        process.Close()


def snapshot(job, engine):
    pids = members(job)
    names = collections.Counter()
    private = working = 0
    try:
        for pid in pids:
            process = psutil.Process(pid)
            names[process.name().lower()] += 1
            info = process.memory_info()
            private += info.private
            working += info.rss
    except psutil.NoSuchProcess:
        return None  # Retry a complete sample if a helper exited mid-read.
    if pids != members(job):
        return None
    if names[engine] != 1:
        raise RuntimeError(f"Expected one {engine} in the job, saw {names}")
    webviews = names["msedgewebview2.exe"]
    if (engine == "rub.exe" and webviews < 2) or (engine == "rub-engine.exe" and webviews):
        raise RuntimeError(f"Unexpected WebView2 process count for {engine}: {names}")
    return dict(private_commit_bytes=private, working_set_bytes=working,
                processes=len(pids), names=dict(sorted(names.items())))


def measure(job, engine, phase, start, loaded):
    readings = []
    for _ in range(5):
        readings.append(wait_until(lambda: snapshot(job, engine), "stable process list", timeout=15))
        time.sleep(0.25)
    result = dict(phase=phase, elapsed_s=round(time.monotonic() - start, 2),
                  page_loads=loaded, readings=readings)
    for key in ("private_commit_bytes", "working_set_bytes", "processes"):
        result[key] = statistics.median(row[key] for row in readings)
    print(engine, phase, result["processes"], "processes,",
          round(result["private_commit_bytes"] / MIB, 1), "MiB private commit", flush=True)
    return result


def close_main_window(job, engine):
    owners = set()
    for pid in members(job):
        with contextlib.suppress(psutil.NoSuchProcess):
            if psutil.Process(pid).name().lower() == engine:
                owners.add(pid)
    candidates = []

    def visit(hwnd, _):
        if win32gui.IsWindowVisible(hwnd):
            pid = win32process.GetWindowThreadProcessId(hwnd)[1]
            if pid in owners:
                x, y, right, bottom = win32gui.GetWindowRect(hwnd)
                candidates.append(((right - x) * (bottom - y), hwnd, pid))
        return True

    win32gui.EnumWindows(visit, None)
    if engine in ("chrome.exe", "chromium.exe"):
        # Chromium uses the same executable for its browser, network,
        # GPU and renderer processes. Only the browser owns visible windows.
        owners = {pid for _, _, pid in candidates}
    if len(owners) != 1 or not candidates:
        raise RuntimeError(f"Cannot identify {engine} window in this job")
    _, hwnd, pid = max(candidates)
    rights = win32con.SYNCHRONIZE | win32con.PROCESS_QUERY_LIMITED_INFORMATION
    handle = win32api.OpenProcess(rights, False, pid)
    try:
        win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
        if win32event.WaitForSingleObject(handle, 30000) != win32event.WAIT_OBJECT_0:
            raise TimeoutError(f"{engine} ignored WM_CLOSE")
        if code := win32process.GetExitCodeProcess(handle):
            raise RuntimeError(f"{engine} exited with code {code}")
    finally:
        handle.Close()


@contextlib.contextmanager
def session(engine):
    # pywin32 expects a string. Never reuse a job across independent runs.
    job = win32job.CreateJobObject(None, "Local\\RUB-Memory-" + uuid.uuid4().hex)
    try:
        kind = win32job.JobObjectExtendedLimitInformation
        limits = win32job.QueryInformationJobObject(job, kind)
        limits["BasicLimitInformation"]["LimitFlags"] |= win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        win32job.SetInformationJobObject(job, kind, limits)
        yield job
        close_main_window(job, engine)
        # Give WebView2 time to flush and release the profile before the
        # restore phase. A lingering crash reporter need not block a rerun.
        deadline = time.monotonic() + 5
        while members(job) and time.monotonic() < deadline:
            time.sleep(0.1)
        if members(job):
            win32job.TerminateJobObject(job, 1)
            wait_until(lambda: not members(job), "test helper shutdown", timeout=10)
    finally:
        job.Close()  # Only the test's own residual helpers can be terminated.


def benchmark(binary, engine, origin, root, quick):
    profile = root / "Data"
    profile.mkdir(parents=True)
    (profile / "settings.json").write_text(json.dumps(SETTINGS), encoding="utf-8")
    env = dict(os.environ, RUB_DATA_DIR=str(profile), LOCALAPPDATA=str(root), RUB_MUTE_AUDIO="1")
    for key in list(env):
        if key.startswith(("WEBVIEW2_", "GST_", "GSTREAMER_", "RUB_")) and key not in ("RUB_DATA_DIR", "RUB_MUTE_AUDIO"):
            del env[key]
    urls = [f"{origin}/page/{i}" for i in range(1, COUNTS[-1] + 1)]
    before = Site.ready.copy()
    start = time.monotonic()
    samples = []

    def wait_for_pages(predicate):
        def ready():
            if not members(job):
                raise RuntimeError(f"{engine} exited before the page loaded")
            return predicate(Site.ready - before)
        wait_until(ready, "loopback page load events", timeout=120)

    def sample(phase):
        time.sleep(4)
        samples.append(measure(job, engine, phase, start, dict(Site.ready - before)))

    with session(engine) as job:
        previous = 0
        for count in COUNTS:
            launch(job, binary, urls[previous:count], env, root)
            wait_for_pages(lambda hits: all(hits[i] for i in range(1, count + 1)))
            last_load = time.monotonic()
            sample(f"{count}_tab" if count == 1 else f"{count}_tabs")
            previous = count
        if not quick:
            # One full 30-second policy poll beyond each threshold. Timers
            # alone don't establish whether the engine released a given tab.
            for due, phase in ((94, "after_sleep_timer"), (154, "after_discard_timer")):
                time.sleep(max(0, last_load + due - time.monotonic()))
                sample(phase)

    windows = json.loads((profile / "session.json").read_text(encoding="utf-8"))["windows"]
    if len(windows) != 1 or [t["url"] for t in windows[0]["tabs"]] != urls:
        raise RuntimeError("Saved session differs from the 20 loopback tabs")
    active = windows[0]["active"] + 1
    before = Site.ready.copy()
    with session(engine) as job:
        launch(job, binary, ["--restore"], env, root)
        wait_for_pages(lambda hits: hits[active])
        sample("session_restored")
    with binary.open("rb") as executable:
        digest = hashlib.file_digest(executable, "sha256").hexdigest()
    return dict(binary=binary.name, sha256=digest, samples=samples)


def summary(report):
    lines = ["## RUB Windows process-tree memory", "",
             "Median of five readings on the same runner. All memory values are MiB.",
             "Private commit includes nonresident memory. Summed working sets count shared pages repeatedly.",
             "Timer rows show elapsed policy thresholds. Restore can load tabs lazily.", "",
             "| Phase | Processes old/new | Private stable | Private beta | Change | Working set stable | Working set beta |",
             "|---|---:|---:|---:|---:|---:|---:|"]
    for old, new in zip(report["baseline"]["samples"], report["beta"]["samples"], strict=True):
        if new["phase"] != old["phase"]:
            raise ValueError("Mismatched sample phases")
        private = [row["private_commit_bytes"] / MIB for row in (old, new)]
        working = [row["working_set_bytes"] / MIB for row in (old, new)]
        change = (private[1] / private[0] - 1) * 100
        lines.append(f"| {old['phase']} | {old['processes']}/{new['processes']} | {private[0]:.1f} | "
                     f"{private[1]:.1f} | {change:+.1f}% | {working[0]:.1f} | {working[1]:.1f} |")
    lines += ["", f"Stable executable SHA-256 {report['baseline']['sha256']}",
              f"Beta commit {report['beta_commit']}", f"WebView2 runtime {report['webview2']}"]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="stable rub.exe")
    parser.add_argument("beta", type=Path, help="packaged rub-beta.exe")
    parser.add_argument("--output", type=Path, default=Path("windows-memory.json"))
    parser.add_argument("--quick", action="store_true", help="skip the two timed idle samples")
    args = parser.parse_args()
    if os.name != "nt" or ctypes.sizeof(ctypes.c_void_p) != 8:
        parser.error("Use 64-bit Windows Python")
    with tempfile.TemporaryDirectory(prefix="rub-memory-") as tmp, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as site:
        server = threading.Thread(target=site.serve_forever, daemon=True)
        server.start()
        origin = f"http://127.0.0.1:{site.server_port}"
        report = dict(platform=platform.platform(), settings=SETTINGS, psutil=psutil.__version__,
                      ram_bytes=psutil.virtual_memory().total, articles_per_page=ARTICLES,
                      beta_commit=os.environ.get("BETA_SHA", "local"),
                      webview2=os.environ.get("WEBVIEW2_VERSION", "unknown"))
        try:
            for key, path, engine in (("baseline", args.baseline, "rub.exe"), ("beta", args.beta, "rub-engine.exe")):
                report[key] = benchmark(path.resolve(strict=True), engine, origin, Path(tmp).resolve(strict=True) / key, args.quick)
        finally:
            site.shutdown()
            server.join()
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    table = summary(report)
    print(table)
    if dest := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(dest, "a", encoding="utf-8") as stream:
            stream.write(table)


if __name__ == "__main__":
    main()
