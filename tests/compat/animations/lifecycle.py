#!/usr/bin/env python3
"""Measure repeated live and detached script effects on a disposable RUB profile."""
import argparse
import http.server
import json
from pathlib import Path
import statistics
import subprocess
import sys
import threading
import time

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE.parents[1] / "tools"))
from harness import isolated_display, launch, wait_until
from memory import memory_kib


PAGE = b"""<!doctype html><meta charset=utf-8><title>Animation lifecycle</title>
<style>
#root { display:flex; flex-wrap: wrap; }
i { display:block; width:24px;height:24px;background:#084; margin:4px; }
</style><div id=root></div><script>
const mark = phase => fetch("/mark/"+phase);
const tick = () => new Promise(requestAnimationFrame);
const frames = [{transform:"translateX(0px)"},{transform:"translateX(8px)"}];
const opts = {duration:800, iterations:Infinity, direction:"alternate"};
function create() {
  for(let i=0; i<64; i++) root.append(document.createElement("i"));
}
function animate() {
  return Array.from(root.children, el => el.animate(frames,opts));
}
async function burst(round) {
  create();
  const active = animate();
  await tick(); await tick();
  if (round === 0) await mark("running");
  for(const a of active) a.cancel();
  root.replaceChildren();
  // These unreferenced, infinite effects form detached target/effect cycles.
  create();
  animate();
  root.replaceChildren();
}
async function eventLoad(rounds) {
  // All targets are detached before their cancel events can be dispatched.
  // A stale queue or a duplicated event is visible in the next batch's count.
  let delivered = 0;
  function observe(e) {
    if (e.isTrusted && e.currentTime === null && e.target.playState === "idle") delivered++;
  }
  for (let round=1; round<=rounds; round++) {
    create();
    for (const a of animate()) {
      a.oncancel = observe;
      a.cancel();
      a.cancel();
    }
    root.replaceChildren();
    await tick(); await tick();
    if (delivered !== round * 64) throw Error("unexpected cancel count " + delivered);
    if (!(round & (round-1)) || round === rounds) await mark("cancelled-" + delivered);
  }
  await tick(); await tick();
  if (delivered !== rounds * 64) throw Error("duplicate event");
  await mark("queue-drained");
}
(async () => {
  if (!location.search) {
    create();
    await mark("static");
    root.replaceChildren();
    for (let i=0; i<8; i++) {
      await burst(i);
      if (i === 3 || i === 7) await mark("removed-"+(i+1));
    }
    if (EVENT_ROUNDS) await eventLoad(EVENT_ROUNDS);
  }
  create();
  const running = animate();
  const before = running[0].currentTime;
  await tick(); await tick(); await tick();
  if (!(running[0].currentTime > before)) throw Error("Timeline stalled");
  await mark("continuous");
})().catch(error=>mark("error-"+encodeURIComponent(String(error))));
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        state = self.server
        body = b""
        if self.path in ("/", "/?continuous"):
            if state.loads:
                body = state.page.replace(b"if (!location.search)", b"if (false)")
            else:
                body = state.page
            state.loads += 1
        elif self.path == "/idle":
            body = b"<!doctype html><title>Idle foreground tab</title><p>Idle</p>"
            state.idle.set()
        elif self.path.startswith("/mark/"):
            mark = self.path[6:]
            if mark.startswith("error-"):
                state.error = mark
            else:
                state.browser_ready.wait(timeout=10)
                state.record(mark)
                if mark == "continuous":
                    state.continuous += 1
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--json", type=Path)
    parser.add_argument("--event-rounds", type=int, default=0, choices=range(0, 129),
                        metavar="0..128", help="cancel and detach 64 animations per frame batch")
    parser.add_argument("--discard", action="store_true", help="wait for 1/2 minute sleep and discard")
    args = parser.parse_args()
    isolated_display(parser)
    samples = []
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as state:
        state.page = PAGE.replace(b"EVENT_ROUNDS", str(args.event_rounds).encode())
        state.loads = state.continuous = 0
        state.error = None
        state.idle = threading.Event()
        state.browser_ready = threading.Event()
        threading.Thread(target=state.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{state.server_port}/"
        try:
            with launch(args.binary, url) as browser:
                def record(phase):
                    time.sleep(.5)
                    readings = []
                    for _ in range(3):
                        browser.alive()
                        readings.append(memory_kib(browser.process.pid))
                        time.sleep(.15)
                    pss, rss, count = map(statistics.median, zip(*readings))
                    sample = dict(phase=phase, pss_mib=round(pss/1024, 1),
                                  rss_mib=round(rss/1024, 1), processes=count)
                    print(json.dumps(sample), flush=True)
                    samples.append(sample)

                def continuous(n):
                    if state.error:
                        raise RuntimeError(state.error)
                    return browser.alive() and state.continuous == n

                state.record = record
                state.browser_ready.set()
                wait_until(lambda: continuous(1), "active effects", timeout=90 + 2 * args.event_rounds)
                subprocess.run([args.binary.resolve(), url+"idle"], env=browser.env, timeout=20, check=True)
                wait_until(lambda: browser.alive() and state.idle.is_set(), "idle tab")
                hidden = time.monotonic()
                record("hidden")
                if args.discard:
                    for due, phase in [(94, "after-sleep-timer"), (154, "after-discard-timer")]:
                        time.sleep(max(0, hidden + due - time.monotonic()))
                        record(phase)
                browser.key("ctrl+1")
                if args.discard:
                    wait_until(lambda: continuous(2), "discarded animation to reload")
                    if state.loads != 2:
                        raise RuntimeError("expected one animation reload")
                record("restored")
                browser.close_tabs(1)
                record("closed")
        finally:
            state.shutdown()
    if args.json:
        args.json.write_text(json.dumps(dict(samples=samples, loads=state.loads,
                                             cancel_events=args.event_rounds * 64), indent=2) + "\n")


if __name__ == "__main__":
    main()
