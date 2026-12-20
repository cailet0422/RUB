"""Drive the public offline Hangul check in an isolated browser."""
import argparse
from contextlib import nullcontext
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import sys
import threading
import time
base=Path(__file__).resolve().parent
root=base.parent if base.name==".github" else base.parents[1]/"RUB"
if base.name==".github": root/= "source"
sys.path.insert(0,str(root/'tests/compat'))
from harness import isolated_display, launch, capture_window, check_capture, wait_until
ap=argparse.ArgumentParser()
ap.add_argument('binary',type=Path)
ap.add_argument('out',type=Path)
ap.add_argument('--chromium',action='store_true')
ap.add_argument('--baseline',action='store_true')
args=ap.parse_args()
isolated_display(ap)
check_capture(ap)
body=(root/'docs/device/RUB-Hangul.html').read_text(encoding="utf-8")
assert body.count('</html>')==1
body=body.replace('</html>',"""<script>
checkHangul().then(value => fetch('/result', {method:'POST',body:JSON.stringify(value)}));
</script></html>""").encode("utf-8")
class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):pass
    def do_GET(self):
        if self.path!='/':return self.send_error(404)
        self.send_response(200)
        self.send_header('Content-Type','text/html;charset=utf-8')
        self.send_header('Content-Length',str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_POST(self):
        if self.path!='/result':return self.send_error(404)
        n=int(self.headers['Content-Length'])
        assert n<10000
        self.server.result=json.loads(self.rfile.read(n))
        self.send_response(204)
        self.end_headers()
desktop=nullcontext()
if os.name=="nt":
    import windows_desktop
    desktop=windows_desktop.fit_hosted_desktop()
with desktop, ThreadingHTTPServer(('127.0.0.1',0),Site) as http:
    http.result=None
    threading.Thread(target=http.serve_forever,daemon=True).start()
    try:
        with launch(args.binary,f'http://127.0.0.1:{http.server_port}/',chromium=args.chromium) as browser:
            if os.name=='nt':browser.resize(1280,820)
            try:
                result=wait_until(lambda:http.result,'all syllables rendered',150)
                def settled():
                    image=capture_window().convert("RGB")
                    return image.tobytes().count(bytes([0,107,101])*10)>30
                wait_until(settled,'test finished and enabled control visible',18)
                time.sleep(.7)
            finally:
                args.out.parent.mkdir(exist_ok=True,parents=True)
                capture_window().save(args.out.with_suffix(".png"))
    finally:
        http.shutdown()
args.out.with_suffix('.json').write_text(json.dumps(result,indent=2)+'\n')
print(result,flush=True)
assert result['total']==11172 and result['blank']+result['repeated']+result['distinct']==11172
if args.baseline:
    assert result['distinct']<11172
else:
    assert result['distinct']==11172 and not result['examples']
