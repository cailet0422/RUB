"""Self-contained byte fixtures. Do not transcode them in the HTTP handler."""
import json
from urllib.parse import quote_plus

STRICT = ('<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01//EN" '
          '"http://www.w3.org/TR/html4/strict.dtd">')
LOOSE = '<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN"'
MODES = {
    "no-doctype": ("", "quirks"),
    "html401-transitional-no-id": (LOOSE + ">", "quirks"),
    "html401-transitional": (LOOSE + ' "http://www.w3.org/TR/html4/loose.dtd">', "limited"),
    "html401-strict": (STRICT, "standards"),
    "html5": ("<!doctype html>", "standards"),
}
MODE_BODY = """
<div id="measure" style="font:24px/36px serif"><img src="/pixel.gif" width="16" height="16" alt=""></div>
<table cellspacing=0 cellpadding=0><tr><td id="cell" style="font:24px/36px serif"><img
src="/pixel.gif" width=16 height=16 alt=""></td></tr></table>
<div style="color:rgb(1,2,3);width:200px"><div id="unitless" class="Foo" style="width:113;color:123456"></div></div>
<style>.foo {height:31px}</style>
"""

# CSS Syntax gives a BOM, transport metadata and @charset precedence over
# the environment encoding. Exercise both positive and conflicting labels.
STYLES = {
    "/parent.css": ("text/css", b'@charset "EUC-KR"; @import "sub.css"; @import "utf8.css";'),
    "/sub.css": ("text/css", '@import "grandchild.css"; .한글{margin-left:17px}'.encode("cp949")),
    "/grandchild.css": ("text/css", '.한글{margin-right:18px}'.encode("cp949")),
    "/utf8.css": ("text/css; charset=UTF-8", '@import "utf8-child.css"; .한글{margin-top:19px}'.encode()),
    "/utf8-child.css": ("text/css", '.한글{margin-bottom:20px}'.encode()),
    "/legacy.css": ("text/css", ".한글{letter-spacing:7px}".encode("cp949")),
    "/invalid.css": ("text/css", ".한글{word-spacing:5px}".encode("cp949")),
    "/bom.css": ("text/css; charset=EUC-KR", ".한글{padding-left:9px}".encode("utf-8-sig")),
    "/transport.css": ("text/css; charset=UTF-8", '@charset "EUC-KR";.한글{padding-right:8px}'.encode()),
    "/at.css": ("text/css", '@charset "UTF-8";.한글{padding-top:6px}'.encode()),
    "/explicit.css": ("text/css", ".한글{padding-bottom:4px}".encode("cp949")),
}

# The cp949 byte pair for "뷁" is outside the KS X 1001 subset, while the
# Encoding Standard maps the web EUC-KR labels to the extended index.
ENCODINGS = {
    # byte codec, HTTP charset, document meta tag, canonical name, decoded text
    "euckr-http": ("euc_kr", "EUC-KR", "", "EUC-KR", "한글 가나다 서울 한국어"),
    "euckr-meta": ("cp949", None, "<meta charset=euc-kr>", "EUC-KR", "한글 뷁 힣"),
    "cp949-http": ("cp949", "windows-949", "", "EUC-KR", "한국 뷁 힣"),
    "cp949-pragma": ("cp949", None, '<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=ks_c_5601-1987">',
                    "EUC-KR", "한글 뷁 힣"),
    "http-over-meta": ("cp949", "EUC-KR", "<meta charset=utf-8>", "EUC-KR", "한글 뷁"),
    "bom-over-http": ("utf-8-sig", "EUC-KR", "<meta charset=windows-1252>", "UTF-8", "한글 뷁"),
    "latin1-http": ("cp1252", "iso-8859-1", "", "windows-1252", "Euro € ‘café’"),
    "sjis-meta": ("shift_jis", None, "<meta charset=shift_jis>", "Shift_JIS", "日本語の表示"),
    "gbk-meta": ("gbk", None, "<meta charset=gb2312>", "GBK", "中文编码测试"),
    "utf8": ("utf-8", "utf-8", "", "UTF-8", "한글 뷁 힣"),
}


def build():
    pages = {}

    def add(name, suite, body, options=None, *, doctype=STRICT, codec="utf-8", header="utf-8", meta=""):
        config = json.dumps(dict(suite=suite, **(options or {})), ensure_ascii=True)
        html = (f"{doctype}<html><head>{meta}<title>{name}</title></head>{body}"
                f'<script>window.fixture={config}</script><script src="/probe.js"></script></body></html>')
        mime = "text/html" + ("; charset=" + header if header else "")
        pages[name] = (mime, html.encode(codec))

    for name, (doctype, mode) in MODES.items():
        add(name, "mode", "<body>" + MODE_BODY, dict(mode=mode), doctype=doctype)
    for name, (codec, header, meta, encoding, value) in ENCODINGS.items():
        add(name, "encoding", f'<body><p id="text">{value}</p>', dict(encoding=encoding, text=value),
            codec=codec, header=header, meta=meta)
    for name, body in PAGES.items():
        add(name, name, body)
    for method, accept in [("get", ""), ("post", ""), ("post", "UTF-8")]:
        # GET and POST both use application/x-www-form-urlencoded. A hidden
        # _charset_ input exposes the actual submission encoding for comparison.
        name = f"form-kr-{method}" + ("-utf8" if accept else "")
        term = "한국어 뷁+&"
        attr = f' accept-charset="{accept}"' if accept else ""
        body = f"""
<body>
<form id="kr" method="{method}" action="/echo/{name}"{attr}>
<input name="q" value="{term}">
<input name="_charset_" type="hidden">
<textarea name="t">1\n2</textarea>
</form>"""
        add(name, "submit", body, codec="cp949", header="EUC-KR")
    add("external-kr", "external", """
<body><p class="한글" id="sample">한글</p>
<link rel="stylesheet" href="/legacy.css">
<link rel="stylesheet" href="/invalid.css" charset="unknown-legacy-label">
<link rel="stylesheet" href="/bom.css">
<link rel="stylesheet" href="/transport.css">
<link rel="stylesheet" href="/at.css">
<script src="/legacy.js"></script>
<script charset="EUC-KR" src="/charset.js"></script>
<a id="query" href="/search?q=한글">한글</a>""",
        dict(text="한글 뷁", query=quote_plus("한글", encoding="cp949")), codec="cp949", header="EUC-KR")
    add("link-charset", "charset", """
<body><p class="한글" id="sample">한글</p>
<link rel="stylesheet" charset="EUC-KR" href="/explicit.css">""")
    add("import-charset", "imports", """
<body><p class="한글" id="sample">한글</p>
<link rel="stylesheet" href="/parent.css">""")
    add("named-frame", "frame", """
<body><form id="sender" action="/frame" target="result" method="get"><input name="a" value="1"></form>
<iframe id="receiver" name="result" src="/empty"></iframe>""")
    return pages


def reply(name, method, data):
    utf8 = name.endswith("-utf8")
    config = dict(suite="echo", method="GET" if name.endswith("-get") else "POST",
                  encoded=quote_plus("한국어 뷁+&", encoding="utf-8" if utf8 else "cp949"),
                  charset="UTF-8" if utf8 else "EUC-KR", received=data.decode("ascii", errors="replace"),
                  actualMethod=method)
    payload = json.dumps(config, ensure_ascii=True).replace("<", r"\u003c")
    return (f'<!doctype html><title>Echo</title><script>window.fixture={payload}</script>'
            '<script src="/probe.js"></script>').encode("ascii")


PAGES = {
    "bodyless": """
<body><iframe id="xml" src="/empty.xml"></iframe>
<iframe id="other" src="/empty"></iframe>
""",
    "restyle": """
<body><div id="bulk"></div>
""",
    "linkColor": """
<body link="#126734" text="#123456"><a id="plain" href="#first">plain</a>
<a id="styled" href="#second" style="color:#cc3300">styled</a>
<a id="unlinked" name="first">target</a>
<a id="korean" lang="ko" href="#first">링크</a>
""",
    "mutations": """
<body topmargin=20 rightmargin=22 bottommargin=24 leftmargin=26>
<img id="edge" src="/pixel.gif" alt="">
<a id="first" href="#target">Link</a><a id="second" name="target">Target</a>
""",
    "hints": """
<body bgcolor="#ffeedd" text="#123456" marginwidth="26" marginheight="21" link="#0102ac">
<a id="link" href="#target">Go</a>
<font id="font" color="cc3300" size="5" face="monospace">Old font</font>
<div id="center" style="width:300px"><center><div id="block" style="width:64px">Text</div></center></div>
<img src="/pixel.gif" id="photo" width=96 height=36 hspace=14 vspace=7 border=3 alt="">
<img src="/pixel.gif" id="float" align=right alt="">
<hr id="line" width=85 align=left size=6 noshade>
<ol id="ordered" type="A" start="4"><li>test</ol><ul id="unordered" type=square><li>test</ul>
<pre id="pre">  a   b</pre>
""",
    "obsolete": """
<body><div style="font:20px serif;width:100px">
<big id="big">X</big><small id="small">x</small><tt id="teletype">text</tt>
<strike id="strike">strike</strike><u id="under">underline</u>
<nobr id="nobr">legacy nowrap text</nobr>
<xmp id="xmp"><b>literal</b> &amp;</xmp>
<listing id="listing">   a   b</listing>
</div><dir id="directory"><li>name</dir>
<div id="isindex"><isindex prompt="text"></div>
""",
    "table": """
<body><div id="frame" style="width:600px">
<table id="table" bgcolor="#eeffdd" width=400 cellspacing=9 cellpadding=6 border=2 align=center>
<caption id="caption" align=bottom>Caption</caption>
<tr bgcolor="#112233" id="row"><td id="cell1" width="40%" align="right" valign=top nowrap>
<div style="display:inline-block;width:23px" id="mark"></div></td>
<td id="cell2" bgcolor="#333366" height=81 valign=bottom>data</td>
<tr><td id="wide" colspan=2>wide</td>
</table></div>
<div id="outside"><table id="foster">before<tr><td>ok</table></div>
""",
    "forms": """
<body><form id="form" name="legacy" action="/not-submitted">
<label id="label" for="userid">Name</label>
<input name="user" id="userid" size="12" maxlength="20" value="initial">
<input name="choice" type="radio" value="first">
<input name="choice" type="radio" value="second" checked>
<input name="box" id="box" type="checkbox" checked>
<select id="city" name="city"><option value="1">Seoul<option value="2" selected>Busan</select>
<textarea id="memo" cols=40 rows=4>line1\r\nline2</textarea>
<input id="picture" type="image" src="/pixel.gif" name="picture">
<button type="button" id="button" onclick="window.legacyClick = this.id + '-' + event.type">Click</button>
</form>
""",
    "dom": """
<body><div id="container"><a name="target" id="anchor">Top</a><a href="#target" id="jump">Go</a>
<img src="/pixel.gif" id="photo" name="logo" alt=""><b id="namedById">text</b>
<script>document.write('<span id="written">parser</span>')</script>
<div id="live"></div><button id="clicker" type="button">Run</button>
</div>
""",
}
