#!/usr/bin/env python3
"""Check RUB's document timelines and visible/hidden rAF scheduling in two tabs."""
import argparse
import http.server
import json
from pathlib import Path
import re
import subprocess
import sys
import threading
import time

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from harness import isolated_display, launch, wait_until

ERROR_REPORTER = b"""<script>
function reportErrorToHarness(value) {
  fetch("/report/error",{method:"POST",body:JSON.stringify(location.pathname+" "+String(value).slice(0,300))});
}
addEventListener("error",e=>reportErrorToHarness(e.message));
addEventListener("unhandledrejection",e=>reportErrorToHarness(e.reason));
</script>"""


PAGE = b"""<!doctype html><title>Animation clocks</title>
<style>div { width:40px; height:40px; background:#319; }</style><div id=target></div>
<iframe src="/frame"></iframe><video muted playsinline></video><audio muted></audio>
<script>
const tick = () => new Promise(requestAnimationFrame);
const send = (phase,values) => fetch("/report/"+phase,{
  method:"POST", body:JSON.stringify(values)
});
(async()=>{
  const media = document.querySelector("video");
  const audio = document.querySelector("audio");
  if (location.search === "?media") {
    media.muted = audio.muted = true;
    media.src = "/clip.webm";
    audio.src = "/clip.ogg";
    await Promise.all([media.play(),audio.play()]);
  }
  const timeline = new DocumentTimeline({originTime:123.456});
  const early = new DocumentTimeline({originTime:-1e100});
  const late = new DocumentTimeline({originTime:1e100});
  const node = document.getElementById("target");
  const animation = new Animation(new KeyframeEffect(node,
    [{transform:"translateX(0)"},{transform:"translateX(300px)"}],
    {duration:1000,iterations:Infinity}),timeline);
  animation.play();
  await animation.ready;
  animation.currentTime = 250;
  animation.playbackRate = 2;
  const initial = await tick(), offset = animation.currentTime;
  const ready = animation.ready;
  let hidden = 0, visible = 0, seenHidden = false, resume = false;
  let previous = initial, maxGap = 0, resumedByEvent = false;
  let pauses = 0;
  media.addEventListener("pause",()=>pauses++);
  audio.addEventListener("pause",()=>pauses++);
  function report(now) {
    return {frame:now,clock:document.timeline.currentTime,custom:timeline.currentTime,
            early:early.currentTime,late:late.currentTime,current:animation.currentTime,
            paused:animation.playState==="paused",identity:ready===animation.ready,hidden,visible,
            maxGap, seenHidden, resumedByEvent, media:media.currentTime, playing:!media.paused,
            sound:audio.currentTime, audioPlaying:!audio.paused, pauses};
  }
  document.addEventListener("visibilitychange",()=>{
    // Closing the window after the test can send another hidden event.
    if(document.hidden && !seenHidden) {
      seenHidden=true;
      send("hidden",report(null));
    } else if (!document.hidden && seenHidden) {
      resumedByEvent=resume=true;
    }
  });
  // Still record clock behavior in builds with missing visibility events.
  document.addEventListener("keydown", e=>{if (e.key==="x" && e.isTrusted) resume=true;});
  function loop(now) {
    maxGap = Math.max(maxGap, now-previous);
    previous = now;
    if (document.hidden) hidden++;
    else visible++;
    if (resume && !document.hidden) {
      const result = report(now);
      result.error = Math.abs((animation.currentTime-offset)-2*(now-initial));
      animation.pause();
      animation.currentTime=625;
      result.position = Math.round(node.getBoundingClientRect().x-document.body.getBoundingClientRect().x);
      result.seek = animation.currentTime;
      result.stopped = animation.playState==="paused";
      send("resumed",result);
      return;
    }
    requestAnimationFrame(loop);
  }
  requestAnimationFrame(loop);
  await send("initial",report(initial));
})().catch(error=>send("error",String(error)));
</script>"""

FRAME = b"""<!doctype html><script>
const send = name => fetch("/report/"+name, {method:"POST",body:JSON.stringify({
  state:document.visibilityState, hidden:document.hidden
})});
document.addEventListener("visibilitychange",()=>{
  if(document.hidden) send("frame-hidden");
  else location.replace("/after-nav");
});
send("frame-initial");
</script>"""

AFTER = b"""<!doctype html><script>
fetch("/report/frame-nav",{method:"POST",body:JSON.stringify({
  state:document.visibilityState, hidden:document.hidden
})});
</script>"""


def clips():
    video = subprocess.check_output([
        "ffmpeg", "-nostdin", "-v", "error", "-filter_threads", "1",
        "-f", "lavfi", "-i", "testsrc2=size=96x64:rate=12:duration=16",
        "-f", "lavfi", "-i", "sine=frequency=220:duration=16",
        "-c:v", "libvpx", "-deadline", "realtime", "-threads", "2",
        "-c:a", "libopus", "-f", "webm", "pipe:1",
    ], timeout=30)
    audio = subprocess.check_output([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
        "sine=frequency=440:duration=16", "-c:a", "libopus", "-f", "ogg", "pipe:1",
    ], timeout=30)
    return {"/clip.webm": ("video/webm", video), "/clip.ogg": ("audio/ogg", audio)}


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, body):
        if body.startswith(b"<!doctype html>"):
            body = body.replace(b"<!doctype html>", b"<!doctype html>" + ERROR_REPORTER, 1)
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path in ("/", "/?media"):
            self.server.loads += 1
            self.answer(PAGE)
        elif self.path == "/frame":
            self.answer(FRAME)
        elif self.path == "/after-nav":
            self.answer(AFTER)
        elif self.path in self.server.clips:
            mime, body = self.server.clips[self.path]
            requested = re.fullmatch(r"bytes=([0-9]{1,10})-([0-9]{0,10})", self.headers.get("Range", ""))
            first, last = 0, len(body)-1
            if requested:
                first = int(requested[1])
                last = min(int(requested[2] or last), last)
                if first > last:
                    return self.send_error(416)
            self.send_response(206 if requested else 200)
            if requested:
                self.send_header("Content-Range", f"bytes {first}-{last}/{len(body)}")
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(last-first+1))
            self.send_header("Accept-Ranges", "bytes")
            self.end_headers()
            self.wfile.write(body[first:last+1])
        elif self.path == "/other":
            self.server.foreground.set()
            self.answer(b"<!doctype html><title>Foreground</title><p>Other tab</p>")
        else:
            self.send_error(404)

    def do_POST(self):
        name = self.path.removeprefix("/report/")
        length = int(self.headers.get("Content-Length", 0))
        phases = ("initial", "hidden", "resumed", "error", "frame-initial", "frame-hidden", "frame-nav")
        if name not in phases or not 0 < length <= 8192:
            return self.send_error(400)
        self.server.reports[name] = json.loads(self.rfile.read(length))
        self.answer(b"ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--json", type=Path)
    parser.add_argument("--media", action="store_true", help="Play generated video and audio (FFmpeg)")
    args = parser.parse_args()
    isolated_display(parser)
    reports = {}
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        server.reports, server.loads = reports, 0
        server.clips = clips() if args.media else {}
        server.foreground = threading.Event()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            url = f"http://127.0.0.1:{server.server_port}/"
            with launch(args.binary, url + ("?media" if args.media else "")) as browser:
                def got(phase):
                    if "error" in reports:
                        raise RuntimeError(reports["error"])
                    return browser.alive() and phase in reports

                wait_until(lambda: got("initial") and got("frame-initial"), "first frame and iframe")
                subprocess.run([args.binary.resolve(), url + "other"], env=browser.env, check=True, timeout=20)
                wait_until(lambda: browser.alive() and server.foreground.is_set(), "background tab")
                time.sleep(2.5)
                browser.key("ctrl+1")
                time.sleep(.8)
                if not got("resumed"):
                    browser.key("x")
                wait_until(lambda: got("resumed"), "foreground frame")
                if "frame-hidden" in reports:
                    until = time.monotonic() + 4
                    while time.monotonic() < until and not got("frame-nav"):
                        time.sleep(.05)
                if "error" in reports:
                    raise RuntimeError(reports["error"])
        finally:
            server.shutdown()
    first, last = reports["initial"], reports["resumed"]
    checks = {
        "same-document": server.loads == 1 and last["identity"],
        "sampled-frame": all(r["frame"] == r["clock"] for r in (first, last)),
        "offset": all(abs(r["clock"] - r["custom"] - 123.456) < .001 for r in (first, last)),
        "large-origins": last["early"] == 1e100 and last["late"] == -1e100,
        "visibility": "hidden" in reports and last["seenHidden"] and last["resumedByEvent"],
        "frame": reports["frame-initial"] == {"state":"visible", "hidden":False}
                 and reports.get("frame-hidden") == {"state":"hidden", "hidden":True},
        "frame-navigation": reports.get("frame-nav") == {"state":"visible", "hidden":False},
        "suspended": last["hidden"] == 0 and last["maxGap"] > 2000,
        "resumed": last["frame"] - first["frame"] > 2000 and last["error"] < .01,
        "seek": last["stopped"] and last["seek"] == 625 and last["position"] in (187, 188),
    }
    if args.media:
        background = reports.get("hidden", first)
        # The final Opus packet is much shorter than a regular Ogg page.
        # A duration probe must not leak it into the first playback segment.
        checks["audio-start"] = 0 <= first["sound"] <= first["clock"] / 1000 + .5
        checks["media"] = (first["playing"] and background["playing"] and last["playing"]
                           and last["pauses"] == 0 and last["media"] - background["media"] > 2)
        checks["audio"] = (first["audioPlaying"] and background["audioPlaying"] and last["audioPlaying"]
                           and last["pauses"] == 0 and last["sound"] - background["sound"] > 2)
    result = {"reports": reports, "checks": checks, "passed": sum(checks.values()),
              "failed": len(checks) - sum(checks.values())}
    if args.json:
        args.json.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))
    return int(not all(checks.values()))


if __name__ == "__main__":
    sys.exit(main())
