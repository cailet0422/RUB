//! Built-in document viewer: converts DOCX / PPTX / HWPX / HWP / XLSX / text files to HTML.
//! PDF pages use an on-demand Rust rasterizer. Servo displays images and media.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use base64::Engine;

use crate::util::{self, esc};
use crate::xml::{self, XNode};

pub fn is_native(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "ico" | "mp4"
            | "webm" | "mp3" | "wav" | "ogg" | "m4a" | "flac" | "html" | "htm"
    )
}

pub fn is_convertible(ext: &str) -> bool {
    matches!(ext, "pdf" | "docx" | "pptx" | "hwpx" | "hwp" | "xlsx") || is_text(ext)
}

fn is_text(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "csv" | "tsv" | "json" | "log" | "xml" | "ini" | "yaml" | "yml"
            | "toml" | "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "java" | "go" | "bat"
            | "ps1" | "sh" | "srt" | "vtt" | "css" | "kt" | "swift" | "sql" | "cfg" | "conf"
    )
}

// ------------------------------------------------------------------ package helper

struct Pkg {
    zip: zip::ZipArchive<std::fs::File>,
    names: Vec<String>,
}

impl Pkg {
    fn open(p: &Path) -> Result<Pkg, String> {
        let f = std::fs::File::open(p).map_err(|e| e.to_string())?;
        let zip = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        let names = (0..zip.len()).filter_map(|i| zip.name_for_index(i).and_then(|r| r.ok()).map(|s| s.to_string())).collect();
        Ok(Pkg { zip, names })
    }
    fn bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        let name = name.trim_start_matches('/');
        let real = if self.names.iter().any(|n| n == name) {
            name.to_string()
        } else {
            self.names.iter().find(|n| n.eq_ignore_ascii_case(name))?.clone()
        };
        let f = self.zip.by_name(&real).ok()?;
        if f.size() > 300 * 1024 * 1024 {
            return None;
        }
        let mut v = Vec::with_capacity(f.size() as usize);
        f.take(300 * 1024 * 1024).read_to_end(&mut v).ok()?;
        Some(v)
    }
    fn xml(&mut self, name: &str) -> Option<XNode> {
        let b = self.bytes(name)?;
        Some(xml::parse(&String::from_utf8_lossy(&b)))
    }
    /// Relationship map for a part: id -> (resolved target, type)
    fn rels(&mut self, part: &str) -> HashMap<String, (String, String)> {
        let (dir, file) = match part.rsplit_once('/') {
            Some((d, f)) => (d.to_string(), f.to_string()),
            None => (String::new(), part.to_string()),
        };
        let rp = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let mut m = HashMap::new();
        if let Some(x) = self.xml(&rp) {
            for r in x.all("Relationship") {
                let (Some(id), Some(t)) = (r.attr("Id"), r.attr("Target")) else { continue };
                let ty = r.attr("Type").unwrap_or("").to_string();
                let target = if r.attr("TargetMode") == Some("External") { t.to_string() } else { resolve(&dir, t) };
                m.insert(id.to_string(), (target, ty));
            }
        }
        m
    }
    fn data_uri(&mut self, name: &str) -> Option<String> {
        let ext = util::ext_of(name);
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            _ => return None,
        };
        let b = self.bytes(name)?;
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
    }
}

fn resolve(base_dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut parts: Vec<&str> = if base_dir.is_empty() { vec![] } else { base_dir.split('/').collect() };
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn safe_href(h: &str) -> Option<String> {
    let l = h.trim().to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://") || l.starts_with("mailto:")).then(|| esc(h.trim()))
}

fn hex_color(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{v}"))
}

// ------------------------------------------------------------------ entry

mod pdf;

pub fn render_page_at(path: &Path, lang: &str, page: usize) -> String {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = util::ext_of(&name);
    let result = if !path.is_file() {
        Err(tr(lang, "notfound").to_string())
    } else {
        match ext.as_str() {
            "pdf" => pdf::page(path, page).map(|b| ("pdf", b)),
            "docx" => Pkg::open(path).and_then(docx).map(|b| ("doc", b)),
            "pptx" => Pkg::open(path).and_then(pptx).map(|b| ("slides", b)),
            "hwpx" => Pkg::open(path).and_then(hwpx).map(|b| ("doc", b)),
            "hwp" => hwp(path, lang).map(|b| ("doc", b)),
            "xlsx" => Pkg::open(path).and_then(xlsx).map(|b| ("sheet", b)),
            e if is_text(e) => text(path, e).map(|b| ("text", b)),
            _ => Err(tr(lang, "unsupported").to_string()),
        }
    };
    let (kind, body) = match result {
        Ok(v) => v,
        Err(e) => (
            "error",
            format!(
                "<div class=\"v-error\"><div class=\"v-error-icon\">!</div><h2>{}</h2><p>{}</p><button class=\"btn primary\" data-act=\"external\">{}</button></div>",
                esc(tr(lang, "fail")),
                esc(&e),
                esc(tr(lang, "external"))
            ),
        ),
    };
    format!(
        r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title>
<link rel="stylesheet" href="/shared/theme.css"><link rel="stylesheet" href="/pages/viewer.css">
<script src="/shared/i18n.js"></script><script src="/shared/brrr.js"></script><script src="/pages/viewer.js" defer></script></head>
<body class="viewer kind-{kind}" data-path="{path}" data-ext="{ext}">
<header class="v-bar"><div class="v-file"><span class="v-badge">{extu}</span><span class="v-name">{title}</span></div>
<div class="v-tools"><button class="icon-btn" data-act="zoom-out" data-tip="zoom_out">−</button><span class="v-zoom">100%</span><button class="icon-btn" data-act="zoom-in" data-tip="zoom_in">+</button>
<span class="v-sep"></span><button class="btn ghost" data-act="save" data-i18n="save">저장</button><button class="btn ghost" data-act="paper" data-i18n="viewer_paper">종이 색상</button><button class="btn ghost" data-act="print" data-i18n="print">인쇄</button><button class="btn ghost" data-act="folder" data-i18n="show_in_folder">폴더 열기</button><button class="btn" data-act="external" data-i18n="open_external">기본 앱으로 열기</button></div></header>
<main class="v-main"><div class="v-zoomer">{body}</div></main></body></html>"#,
        lang = esc(lang),
        title = esc(&name),
        kind = kind,
        path = esc(&path.to_string_lossy()),
        ext = esc(&ext),
        extu = esc(&ext.to_uppercase()),
        body = body
    )
}

fn tr(lang: &str, key: &str) -> &'static str {
    match (lang, key) {
        ("en", "notfound") => "The file could not be found.",
        ("ja", "notfound") => "ファイルが見つかりません。",
        (_, "notfound") => "파일을 찾을 수 없습니다.",
        ("en", "unsupported") => "This format is not supported by the built-in viewer.",
        ("ja", "unsupported") => "この形式は内蔵ビューアーで表示できません。",
        (_, "unsupported") => "내장 뷰어가 지원하지 않는 형식입니다.",
        ("en", "fail") => "Cannot display this document",
        ("ja", "fail") => "文書を表示できません",
        (_, "fail") => "문서를 표시할 수 없습니다",
        ("en", "external") => "Open with default app",
        ("ja", "external") => "既定のアプリで開く",
        (_, "external") => "기본 앱으로 열기",
        ("en", "encrypted") => "Password-protected or distribution-only HWP files are not supported.",
        ("ja", "encrypted") => "暗号化・配布用HWP文書には対応していません。",
        (_, "encrypted") => "암호가 걸려 있거나 배포용으로 저장된 HWP 문서는 지원하지 않습니다.",
        ("en", "hwpnote") => "Legacy HWP files are shown as text only.",
        ("ja", "hwpnote") => "旧HWP形式はテキストのみ表示されます。",
        (_, "hwpnote") => "구형 HWP 문서는 텍스트 위주로 표시됩니다. 서식이 필요하면 HWPX로 저장하세요.",
        _ => "",
    }
}

// ------------------------------------------------------------------ DOCX

struct Docx {
    pkg: Pkg,
    rels: HashMap<String, (String, String)>,
    heading: HashMap<String, u8>,
    list_styles: std::collections::HashSet<String>,
}

fn docx(mut pkg: Pkg) -> Result<String, String> {
    let doc = pkg.xml("word/document.xml").ok_or("word/document.xml 없음")?;
    let rels = pkg.rels("word/document.xml");
    let mut heading = HashMap::new();
    let mut list_styles = std::collections::HashSet::new();
    if let Some(st) = pkg.xml("word/styles.xml") {
        for s in st.all("style") {
            let Some(id) = s.attr("styleId") else { continue };
            if s.child("pPr").and_then(|p| p.child("numPr")).is_some() {
                list_styles.insert(id.to_string());
            }
            let name = s.child("name").and_then(|n| n.attr("val")).unwrap_or("").to_lowercase();
            let lvl = if name == "title" {
                Some(1u8)
            } else if let Some(rest) = name.strip_prefix("heading ") {
                rest.trim().parse::<u8>().ok()
            } else {
                s.child("pPr")
                    .and_then(|p| p.child("outlineLvl"))
                    .and_then(|o| o.attr_f("val"))
                    .map(|v| v as u8 + 1)
            };
            if let Some(l) = lvl {
                heading.insert(id.to_string(), l.clamp(1, 6));
            }
        }
    }
    let body = doc.find("body").ok_or("본문 없음")?;
    let mut d = Docx { pkg, rels, heading, list_styles };
    let mut out = String::new();
    d.blocks(body, &mut out);
    // page geometry
    let (mut w, mut pad) = (794.0, 72.0);
    if let Some(sz) = body.find("pgSz").and_then(|s| s.attr_f("w")) {
        w = (sz / 15.0).clamp(400.0, 1600.0);
    }
    if let Some(l) = body.find("pgMar").and_then(|s| s.attr_f("left")) {
        pad = (l / 15.0).clamp(16.0, 160.0);
    }
    Ok(format!("<article class=\"page\" style=\"width:{w:.0}px;padding:{pad:.0}px\">{out}</article>"))
}

impl Docx {
    fn blocks(&mut self, node: &XNode, out: &mut String) {
        for el in node.elems() {
            match el.name.as_str() {
                "p" => self.para(el, out),
                "tbl" => self.table(el, out),
                "sdt" => {
                    if let Some(c) = el.child("sdtContent") {
                        self.blocks(c, out)
                    }
                }
                "customXml" | "ins" => self.blocks(el, out),
                _ => {}
            }
        }
    }

    fn para(&mut self, p: &XNode, out: &mut String) {
        let ppr = p.child("pPr");
        let style_id = ppr.and_then(|x| x.child("pStyle")).and_then(|s| s.attr("val"));
        let h = style_id.and_then(|s| self.heading.get(s).copied()).or_else(|| {
            ppr.and_then(|x| x.child("outlineLvl"))
                .and_then(|o| o.attr_f("val"))
                .map(|v| (v as u8 + 1).min(6))
        });
        let mut style = String::new();
        if let Some(jc) = ppr.and_then(|x| x.child("jc")).and_then(|j| j.attr("val")) {
            match jc {
                "center" => style.push_str("text-align:center;"),
                "right" | "end" => style.push_str("text-align:right;"),
                "both" | "distribute" => style.push_str("text-align:justify;"),
                _ => {}
            }
        }
        if let Some(ind) = ppr.and_then(|x| x.child("ind")) {
            if let Some(l) = ind.attr_f("left").or_else(|| ind.attr_f("start")) {
                if l > 0.0 {
                    style.push_str(&format!("margin-left:{:.0}px;", l / 15.0));
                }
            }
            if let Some(f) = ind.attr_f("firstLine") {
                style.push_str(&format!("text-indent:{:.0}px;", f / 15.0));
            }
        }
        let mut inner = String::new();
        let num = ppr.and_then(|x| x.child("numPr"));
        let style_list = style_id.map(|s| self.list_styles.contains(s)).unwrap_or(false);
        if num.is_some() || style_list {
            let lvl = num.and_then(|n| n.child("ilvl")).and_then(|i| i.attr_f("val")).unwrap_or(0.0);
            style.push_str(&format!("margin-left:{:.0}px;", 22.0 * (lvl + 1.0)));
            inner.push_str(if lvl as i32 % 2 == 0 { "<span class=\"bullet\">•</span>" } else { "<span class=\"bullet\">◦</span>" });
        }
        self.inline(p, &mut inner);
        let empty = inner.trim().is_empty();
        let tag = h.map(|l| format!("h{l}")).unwrap_or_else(|| "p".into());
        out.push_str(&format!(
            "<{tag}{}>{}</{tag}>",
            if style.is_empty() { String::new() } else { format!(" style=\"{style}\"") },
            if empty { "&nbsp;" } else { &inner }
        ));
    }

    fn inline(&mut self, node: &XNode, out: &mut String) {
        for el in node.elems() {
            match el.name.as_str() {
                "r" => self.run(el, out),
                "hyperlink" => {
                    let href = el
                        .attr("r:id")
                        .and_then(|id| self.rels.get(id))
                        .and_then(|(t, _)| safe_href(t));
                    if let Some(h) = &href {
                        out.push_str(&format!("<a href=\"{h}\" target=\"_blank\">"));
                    }
                    self.inline(el, out);
                    if href.is_some() {
                        out.push_str("</a>");
                    }
                }
                "ins" | "smartTag" | "fldSimple" | "customXml" | "bdo" | "dir" => self.inline(el, out),
                "sdt" => {
                    if let Some(c) = el.child("sdtContent") {
                        self.inline(c, out)
                    }
                }
                "oMath" | "oMathPara" => {
                    out.push_str(&format!("<span class=\"math\">{}</span>", esc(&el.text())));
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, r: &XNode, out: &mut String) {
        let mut css = String::new();
        if let Some(rpr) = r.child("rPr") {
            let on = |n: &str| rpr.child(n).map(|x| !matches!(x.attr("val"), Some("0") | Some("false") | Some("none"))).unwrap_or(false);
            if on("b") {
                css.push_str("font-weight:700;");
            }
            if on("i") {
                css.push_str("font-style:italic;");
            }
            let mut deco = vec![];
            if on("u") {
                deco.push("underline");
            }
            if on("strike") || on("dstrike") {
                deco.push("line-through");
            }
            if !deco.is_empty() {
                css.push_str(&format!("text-decoration:{};", deco.join(" ")));
            }
            if let Some(c) = rpr.child("color").and_then(|c| c.attr("val")).and_then(hex_color) {
                css.push_str(&format!("color:{c};"));
            }
            if let Some(sz) = rpr.child("sz").and_then(|s| s.attr_f("val")) {
                css.push_str(&format!("font-size:{:.1}pt;", sz / 2.0));
            }
            if let Some(hl) = rpr.child("highlight").and_then(|h| h.attr("val")) {
                let c = match hl {
                    "yellow" => "#fff59d",
                    "green" => "#b9f6ca",
                    "cyan" => "#b2ebf2",
                    "magenta" => "#f8bbd0",
                    "red" => "#ffcdd2",
                    "blue" => "#bbdefb",
                    "lightGray" => "#e0e0e0",
                    "darkGray" => "#9e9e9e",
                    _ => "",
                };
                if !c.is_empty() {
                    css.push_str(&format!("background:{c};"));
                }
            }
            if let Some(fill) = rpr.child("shd").and_then(|s| s.attr("fill")).and_then(hex_color) {
                css.push_str(&format!("background:{fill};"));
            }
            match rpr.child("vertAlign").and_then(|v| v.attr("val")) {
                Some("superscript") => css.push_str("vertical-align:super;font-size:smaller;"),
                Some("subscript") => css.push_str("vertical-align:sub;font-size:smaller;"),
                _ => {}
            }
        }
        let mut content = String::new();
        for c in r.elems() {
            match c.name.as_str() {
                "t" | "delText" => {
                    if c.name == "t" {
                        content.push_str(&esc(&c.text()))
                    }
                }
                "tab" | "ptab" => content.push_str("<span class=\"tab\"></span>"),
                "br" | "cr" => {
                    if c.attr("type") == Some("page") {
                        content.push_str("<hr class=\"pagebreak\">")
                    } else {
                        content.push_str("<br>")
                    }
                }
                "noBreakHyphen" => content.push('‑'),
                "sym" => {
                    if let Some(ch) = c.attr("char").and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
                        content.push_str(&esc(&ch.to_string()));
                    }
                }
                "drawing" => self.drawing(c, &mut content),
                "pict" | "object" => {
                    for im in c.all("imagedata") {
                        if let Some(uri) = im.attr("r:id").and_then(|id| self.image(id)) {
                            content.push_str(&format!("<img src=\"{uri}\" alt=\"\">"));
                        }
                    }
                }
                _ => {}
            }
        }
        if content.is_empty() {
            return;
        }
        if css.is_empty() {
            out.push_str(&content);
        } else {
            out.push_str(&format!("<span style=\"{css}\">{content}</span>"));
        }
    }

    fn drawing(&mut self, d: &XNode, out: &mut String) {
        let w = d.find("extent").and_then(|e| e.attr_f("cx")).map(|cx| cx / 9525.0);
        for blip in d.all("blip") {
            if let Some(uri) = blip.attr("r:embed").and_then(|id| self.image(id)) {
                match w {
                    Some(w) => out.push_str(&format!("<img src=\"{uri}\" alt=\"\" style=\"width:{w:.0}px\">")),
                    None => out.push_str(&format!("<img src=\"{uri}\" alt=\"\">")),
                }
            }
        }
        for tb in d.all("txbxContent") {
            let mut inner = String::new();
            self.blocks(tb, &mut inner);
            out.push_str(&format!("<span class=\"textbox\">{inner}</span>"));
        }
    }

    fn image(&mut self, rid: &str) -> Option<String> {
        let (t, _) = self.rels.get(rid)?.clone();
        self.pkg.data_uri(&t)
    }

    fn table(&mut self, t: &XNode, out: &mut String) {
        out.push_str("<table class=\"doc-table\">");
        for tr in t.kids("tr") {
            out.push_str("<tr>");
            for tc in tr.kids("tc") {
                let tcpr = tc.child("tcPr");
                let span = tcpr.and_then(|p| p.child("gridSpan")).and_then(|g| g.attr_f("val")).unwrap_or(1.0) as u32;
                let cont = tcpr
                    .and_then(|p| p.child("vMerge"))
                    .map(|v| v.attr("val") != Some("restart"))
                    .unwrap_or(false);
                let mut st = String::new();
                if let Some(f) = tcpr.and_then(|p| p.child("shd")).and_then(|s| s.attr("fill")).and_then(hex_color) {
                    st.push_str(&format!("background:{f};"));
                }
                if cont {
                    st.push_str("border-top-color:transparent;");
                }
                out.push_str(&format!(
                    "<td{}{}>",
                    if span > 1 { format!(" colspan=\"{span}\"") } else { String::new() },
                    if st.is_empty() { String::new() } else { format!(" style=\"{st}\"") }
                ));
                if !cont {
                    self.blocks(tc, out);
                }
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
    }
}

// ------------------------------------------------------------------ PPTX

#[derive(Clone, Copy)]
struct Tf {
    ox: f64,
    oy: f64,
    sx: f64,
    sy: f64,
    cx0: f64,
    cy0: f64,
}
impl Tf {
    fn id() -> Tf {
        Tf { ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0, cx0: 0.0, cy0: 0.0 }
    }
    fn pt(&self, x: f64, y: f64) -> (f64, f64) {
        (self.ox + (x - self.cx0) * self.sx, self.oy + (y - self.cy0) * self.sy)
    }
}

#[derive(Clone, Copy)]
struct Xfrm {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
}

fn read_xfrm(x: &XNode) -> Option<Xfrm> {
    let off = x.child("off")?;
    let ext = x.child("ext")?;
    Some(Xfrm {
        x: off.attr_f("x").unwrap_or(0.0),
        y: off.attr_f("y").unwrap_or(0.0),
        w: ext.attr_f("cx").unwrap_or(0.0),
        h: ext.attr_f("cy").unwrap_or(0.0),
        rot: x.attr_f("rot").unwrap_or(0.0) / 60000.0,
    })
}

struct Pptx {
    pkg: Pkg,
    cx: f64,
    cy: f64,
    theme: HashMap<String, String>,
}

#[derive(Default)]
struct PhMap {
    by_idx: HashMap<String, Xfrm>,
    by_type: HashMap<String, Xfrm>,
}

fn pptx(mut pkg: Pkg) -> Result<String, String> {
    let pres = pkg.xml("ppt/presentation.xml").ok_or("ppt/presentation.xml 없음")?;
    let rels = pkg.rels("ppt/presentation.xml");
    let sz = pres.find("sldSz");
    let cx = sz.and_then(|s| s.attr_f("cx")).unwrap_or(12192000.0);
    let cy = sz.and_then(|s| s.attr_f("cy")).unwrap_or(6858000.0);
    if !cx.is_finite() || !cy.is_finite() || cx < 1.0 || cy < 1.0 {
        return Err("잘못된 슬라이드 크기".into());
    }
    let mut theme = HashMap::new();
    if let Some(t) = pkg.xml("ppt/theme/theme1.xml") {
        if let Some(cs) = t.find("clrScheme") {
            for c in cs.elems() {
                let v = c
                    .child("srgbClr")
                    .and_then(|s| s.attr("val"))
                    .or_else(|| c.child("sysClr").and_then(|s| s.attr("lastClr")));
                if let Some(v) = v.and_then(hex_color) {
                    theme.insert(c.name.clone(), v);
                }
            }
        }
    }
    let mut p = Pptx { pkg, cx, cy, theme };
    let mut out = String::new();
    let ids: Vec<String> = pres
        .find("sldIdLst")
        .map(|l| l.kids("sldId").filter_map(|s| s.attr("r:id").map(String::from)).collect())
        .unwrap_or_default();
    for (i, rid) in ids.iter().enumerate() {
        if let Some((target, _)) = rels.get(rid) {
            let s = p.slide(target);
            out.push_str(&format!("<div class=\"slide-wrap\"><div class=\"slide-num\">{}</div>{s}</div>", i + 1));
        }
    }
    if out.is_empty() {
        return Err("슬라이드 없음".into());
    }
    Ok(format!("<div class=\"slides\">{out}</div>"))
}

impl Pptx {
    fn color(&self, fill: &XNode) -> Option<String> {
        let base = if let Some(s) = fill.child("srgbClr") {
            (hex_color(s.attr("val")?)?, s)
        } else if let Some(s) = fill.child("schemeClr") {
            let key = match s.attr("val")? {
                "tx1" => "dk1",
                "bg1" => "lt1",
                "tx2" => "dk2",
                "bg2" => "lt2",
                k => k,
            };
            (self.theme.get(key)?.clone(), s)
        } else if let Some(s) = fill.child("sysClr") {
            (hex_color(s.attr("lastClr")?)?, s)
        } else if let Some(s) = fill.child("prstClr") {
            (s.attr("val")?.to_string(), s)
        } else {
            return None;
        };
        let (col, node) = base;
        let alpha = node.child("alpha").and_then(|a| a.attr_f("val")).map(|v| v / 100000.0);
        let lum_mod = node.child("lumMod").and_then(|a| a.attr_f("val")).map(|v| v / 100000.0);
        let lum_off = node.child("lumOff").and_then(|a| a.attr_f("val")).map(|v| v / 100000.0);
        if col.starts_with('#') && (alpha.is_some() || lum_mod.is_some() || lum_off.is_some()) {
            let r = u8::from_str_radix(&col[1..3], 16).unwrap_or(0) as f64;
            let g = u8::from_str_radix(&col[3..5], 16).unwrap_or(0) as f64;
            let b = u8::from_str_radix(&col[5..7], 16).unwrap_or(0) as f64;
            let (m, o) = (lum_mod.unwrap_or(1.0), lum_off.unwrap_or(0.0));
            let f = |c: f64| ((c * m) + 255.0 * o).clamp(0.0, 255.0);
            return Some(format!("rgba({:.0},{:.0},{:.0},{:.3})", f(r), f(g), f(b), alpha.unwrap_or(1.0)));
        }
        Some(col)
    }

    fn fill_css(&mut self, sppr: Option<&XNode>, rels: &HashMap<String, (String, String)>) -> String {
        let Some(sppr) = sppr else { return String::new() };
        if sppr.child("noFill").is_some() {
            return String::new();
        }
        if let Some(f) = sppr.child("solidFill").and_then(|f| self.color(f)) {
            return format!("background:{f};");
        }
        if let Some(g) = sppr.child("gradFill") {
            let stops: Vec<String> = g
                .all("gs")
                .iter()
                .filter_map(|gs| {
                    let c = self.color(gs)?;
                    let pos = gs.attr_f("pos").unwrap_or(0.0) / 1000.0;
                    Some(format!("{c} {pos:.0}%"))
                })
                .collect();
            if stops.len() >= 2 {
                return format!("background:linear-gradient(180deg,{});", stops.join(","));
            }
        }
        if let Some(b) = sppr.child("blipFill").and_then(|b| b.find("blip")).and_then(|b| b.attr("r:embed")) {
            if let Some((t, _)) = rels.get(b) {
                if let Some(uri) = self.pkg.data_uri(&t.clone()) {
                    return format!("background:url('{uri}') center/cover no-repeat;");
                }
            }
        }
        String::new()
    }

    fn bg_of(&mut self, x: &XNode, rels: &HashMap<String, (String, String)>) -> Option<String> {
        let bg = x.find("bg")?;
        if let Some(pr) = bg.child("bgPr") {
            let c = self.fill_css(Some(pr), rels);
            if !c.is_empty() {
                return Some(c);
            }
        }
        if let Some(r) = bg.child("bgRef") {
            if let Some(c) = self.color(r) {
                return Some(format!("background:{c};"));
            }
        }
        None
    }

    fn ph_map(&self, x: &XNode, m: &mut PhMap) {
        for sp in x.all("sp") {
            let Some(ph) = sp.find("ph") else { continue };
            let Some(xf) = sp.child("spPr").and_then(|s| s.child("xfrm")).and_then(read_xfrm) else { continue };
            if let Some(idx) = ph.attr("idx") {
                m.by_idx.entry(idx.to_string()).or_insert(xf);
            }
            let ty = ph.attr("type").unwrap_or("body").to_string();
            m.by_type.entry(ty).or_insert(xf);
        }
    }

    fn slide(&mut self, path: &str) -> String {
        let Some(x) = self.pkg.xml(path) else { return String::new() };
        let rels = self.pkg.rels(path);
        let layout = rels.values().find(|(_, t)| t.ends_with("/slideLayout")).map(|(p, _)| p.clone());
        let mut ph = PhMap::default();
        let mut bg = self.bg_of(&x, &rels);
        if let Some(lp) = layout {
            if let Some(lx) = self.pkg.xml(&lp) {
                let lrels = self.pkg.rels(&lp);
                self.ph_map(&lx, &mut ph);
                if bg.is_none() {
                    bg = self.bg_of(&lx, &lrels);
                }
                if let Some((mp, _)) = lrels.values().find(|(_, t)| t.ends_with("/slideMaster")).cloned() {
                    if let Some(mx) = self.pkg.xml(&mp) {
                        let mrels = self.pkg.rels(&mp);
                        self.ph_map(&mx, &mut ph);
                        if bg.is_none() {
                            bg = self.bg_of(&mx, &mrels);
                        }
                    }
                }
            }
        }
        let mut out = String::new();
        if let Some(tree) = x.find("spTree") {
            self.shapes(tree, &rels, &ph, Tf::id(), &mut out);
        }
        format!(
            "<section class=\"slide\" style=\"height:calc(var(--slide-width) * {:.9});{}\">{out}</section>",
            self.cy / self.cx,
            bg.unwrap_or_else(|| "background:#fff;".into())
        )
    }

    fn shapes(&mut self, tree: &XNode, rels: &HashMap<String, (String, String)>, ph: &PhMap, tf: Tf, out: &mut String) {
        for el in tree.elems() {
            match el.name.as_str() {
                "sp" | "cxnSp" => self.shape(el, rels, ph, tf, out),
                "pic" => self.pic(el, rels, ph, tf, out),
                "grpSp" => {
                    let gx = el.child("grpSpPr").and_then(|g| g.child("xfrm"));
                    let mut ntf = tf;
                    if let Some(gx) = gx {
                        if let (Some(xf), Some(choff), Some(chext)) = (read_xfrm(gx), gx.child("chOff"), gx.child("chExt")) {
                            let (ox, oy) = tf.pt(xf.x, xf.y);
                            let cw = chext.attr_f("cx").unwrap_or(1.0).max(1.0);
                            let ch = chext.attr_f("cy").unwrap_or(1.0).max(1.0);
                            ntf = Tf {
                                ox,
                                oy,
                                sx: tf.sx * xf.w / cw,
                                sy: tf.sy * xf.h / ch,
                                cx0: choff.attr_f("x").unwrap_or(0.0),
                                cy0: choff.attr_f("y").unwrap_or(0.0),
                            };
                        }
                    }
                    self.shapes(el, rels, ph, ntf, out);
                }
                "graphicFrame" => self.frame(el, ph, tf, out),
                "AlternateContent" => {
                    if let Some(f) = el.child("Fallback").or_else(|| el.child("Choice")) {
                        self.shapes(f, rels, ph, tf, out);
                    }
                }
                _ => {}
            }
        }
    }

    fn place(&self, el: &XNode, xfrm: Option<&XNode>, ph: &PhMap, tf: Tf) -> Option<(String, Option<String>)> {
        let phn = el.find("ph");
        let ph_type = phn.map(|p| p.attr("type").unwrap_or("body").to_string());
        let xf = xfrm.and_then(read_xfrm).or_else(|| {
            let p = phn?;
            p.attr("idx")
                .and_then(|i| ph.by_idx.get(i))
                .or_else(|| ph.by_type.get(p.attr("type").unwrap_or("body")))
                .copied()
        })?;
        let (x, y) = tf.pt(xf.x, xf.y);
        let (w, h) = (xf.w * tf.sx, xf.h * tf.sy);
        let mut css = format!(
            "left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%;",
            x / self.cx * 100.0,
            y / self.cy * 100.0,
            w / self.cx * 100.0,
            h / self.cy * 100.0
        );
        if xf.rot.abs() > 0.01 {
            css.push_str(&format!("transform:rotate({:.2}deg);", xf.rot));
        }
        Some((css, ph_type))
    }

    fn shape(&mut self, el: &XNode, rels: &HashMap<String, (String, String)>, ph: &PhMap, tf: Tf, out: &mut String) {
        let sppr = el.child("spPr");
        let Some((mut css, ph_type)) = self.place(el, sppr.and_then(|s| s.child("xfrm")), ph, tf) else { return };
        css.push_str(&self.fill_css(sppr, rels));
        if let Some(ln) = sppr.and_then(|s| s.child("ln")) {
            if ln.child("noFill").is_none() {
                if let Some(c) = ln.child("solidFill").and_then(|f| self.color(f)) {
                    let w = ln.attr_f("w").unwrap_or(12700.0) / 12700.0;
                    css.push_str(&format!("border:calc(var(--slide-width) * {:.8}) solid {c};", (w * 12700.0 / self.cx).max(0.0005)));
                }
            }
        }
        if let Some(g) = sppr.and_then(|s| s.child("prstGeom")).and_then(|g| g.attr("prst")) {
            match g {
                "ellipse" => css.push_str("border-radius:50%;"),
                "roundRect" => css.push_str("border-radius:8%;"),
                _ => {}
            }
        }
        let mut inner = String::new();
        if let Some(tx) = el.child("txBody") {
            let anchor = tx.child("bodyPr").and_then(|b| b.attr("anchor")).unwrap_or(match ph_type.as_deref() {
                Some("ctrTitle") => "b",
                Some("title") => "ctr",
                _ => "t",
            });
            css.push_str(match anchor {
                "ctr" => "justify-content:center;",
                "b" => "justify-content:flex-end;",
                _ => "justify-content:flex-start;",
            });
            inner = self.text_body(tx, ph_type.as_deref());
        }
        if inner.is_empty() && !css.contains("background") && !css.contains("border:") {
            return;
        }
        out.push_str(&format!("<div class=\"shape\" style=\"{css}\">{inner}</div>"));
    }

    fn pt_css(&self, pt: f64) -> String {
        // DrawingML stores geometry in English Metric Units (12,700 per point).
        format!("font-size:calc(var(--slide-width) * {:.8});", pt * 12700.0 / self.cx)
    }

    fn text_body(&mut self, tx: &XNode, ph_type: Option<&str>) -> String {
        let default_pt = match ph_type {
            Some("title") | Some("ctrTitle") => 40.0,
            Some("subTitle") => 22.0,
            Some(_) => 18.0,
            None => 16.0,
        };
        let bullets_default = matches!(ph_type, Some("body") | Some("obj"));
        let center_default = matches!(ph_type, Some("ctrTitle") | Some("subTitle"));
        let mut out = String::new();
        for p in tx.kids("p") {
            let ppr = p.child("pPr");
            let lvl = ppr.and_then(|x| x.attr_f("lvl")).unwrap_or(0.0);
            let mut pcss = String::new();
            match ppr.and_then(|x| x.attr("algn")) {
                Some("ctr") => pcss.push_str("text-align:center;"),
                Some("r") => pcss.push_str("text-align:right;"),
                Some("just") | Some("dist") => pcss.push_str("text-align:justify;"),
                Some(_) => {}
                None if center_default => pcss.push_str("text-align:center;"),
                None => {}
            }
            if lvl > 0.0 {
                pcss.push_str(&format!("margin-left:{:.1}em;", lvl * 1.5));
            }
            let mut size = p
                .child("endParaRPr")
                .and_then(|r| r.attr_f("sz"))
                .map(|s| s / 100.0);
            let mut runs = String::new();
            for r in p.elems() {
                match r.name.as_str() {
                    "r" | "fld" => {
                        let rpr = r.child("rPr");
                        let mut rc = String::new();
                        if let Some(rp) = rpr {
                            if let Some(s) = rp.attr_f("sz") {
                                size.get_or_insert(s / 100.0);
                                rc.push_str(&self.pt_css(s / 100.0));
                            }
                            if rp.attr("b") == Some("1") {
                                rc.push_str("font-weight:700;");
                            }
                            if rp.attr("i") == Some("1") {
                                rc.push_str("font-style:italic;");
                            }
                            if rp.attr("u").map(|u| u != "none").unwrap_or(false) {
                                rc.push_str("text-decoration:underline;");
                            }
                            if let Some(c) = rp.child("solidFill").and_then(|f| self.color(f)) {
                                rc.push_str(&format!("color:{c};"));
                            }
                        }
                        let t = r.child("t").map(|t| t.text()).unwrap_or_default();
                        if t.is_empty() {
                            continue;
                        }
                        if rc.is_empty() {
                            runs.push_str(&esc(&t));
                        } else {
                            runs.push_str(&format!("<span style=\"{rc}\">{}</span>", esc(&t)));
                        }
                    }
                    "br" => runs.push_str("<br>"),
                    _ => {}
                }
            }
            let has_text = !runs.is_empty();
            if has_text {
                let bu_none = ppr.map(|x| x.child("buNone").is_some()).unwrap_or(false);
                let bu_char = ppr.and_then(|x| x.child("buChar")).and_then(|b| b.attr("char")).map(String::from);
                let bu_auto = ppr.map(|x| x.child("buAutoNum").is_some()).unwrap_or(false);
                let bullet = if bu_none {
                    None
                } else if let Some(c) = bu_char {
                    Some(c)
                } else if bu_auto {
                    Some("▪".into())
                } else if bullets_default {
                    Some("•".into())
                } else {
                    None
                };
                if let Some(b) = bullet {
                    runs = format!("<span class=\"bu\">{}</span>{runs}", esc(&b));
                }
            }
            let pt = size.unwrap_or(default_pt - lvl * 2.0);
            pcss.push_str(&self.pt_css(pt));
            out.push_str(&format!(
                "<p style=\"{pcss}\">{}</p>",
                if has_text { runs } else { "&nbsp;".into() }
            ));
        }
        if out.replace("&nbsp;", "").replace("<p style=\"", "").is_empty() {
            return String::new();
        }
        out
    }

    fn pic(&mut self, el: &XNode, rels: &HashMap<String, (String, String)>, ph: &PhMap, tf: Tf, out: &mut String) {
        let Some((css, _)) = self.place(el, el.child("spPr").and_then(|s| s.child("xfrm")), ph, tf) else { return };
        let Some(rid) = el.find("blip").and_then(|b| b.attr("r:embed")) else { return };
        let Some((t, _)) = rels.get(rid) else { return };
        match self.pkg.data_uri(&t.clone()) {
            Some(uri) => out.push_str(&format!("<img class=\"shape pic\" style=\"{css}\" src=\"{uri}\" alt=\"\">")),
            None => out.push_str(&format!("<div class=\"shape pic-missing\" style=\"{css}\"></div>")),
        }
    }

    fn frame(&mut self, el: &XNode, ph: &PhMap, tf: Tf, out: &mut String) {
        let Some(tbl) = el.find("tbl") else { return };
        let Some((css, _)) = self.place(el, el.child("xfrm"), ph, tf) else { return };
        let mut t = String::from("<table class=\"slide-table\">");
        for tr in tbl.kids("tr") {
            t.push_str("<tr>");
            for tc in tr.kids("tc") {
                if tc.attr("hMerge") == Some("1") || tc.attr("vMerge") == Some("1") {
                    continue;
                }
                let span = tc.attr_f("gridSpan").unwrap_or(1.0) as u32;
                let rspan = tc.attr_f("rowSpan").unwrap_or(1.0) as u32;
                let fill = tc.child("tcPr").and_then(|p| p.child("solidFill")).and_then(|f| self.color(f));
                let body = tc.child("txBody").map(|b| self.text_body(b, None)).unwrap_or_default();
                t.push_str(&format!(
                    "<td{}{}{}>{body}</td>",
                    if span > 1 { format!(" colspan=\"{span}\"") } else { String::new() },
                    if rspan > 1 { format!(" rowspan=\"{rspan}\"") } else { String::new() },
                    fill.map(|f| format!(" style=\"background:{f}\"")).unwrap_or_default()
                ));
            }
            t.push_str("</tr>");
        }
        t.push_str("</table>");
        out.push_str(&format!("<div class=\"shape\" style=\"{css}\">{t}</div>"));
    }
}

// ------------------------------------------------------------------ HWPX

#[derive(Default, Clone)]
struct CharPr {
    css: String,
}

struct Hwpx {
    pkg: Pkg,
    chars: HashMap<String, CharPr>,
    paras: HashMap<String, String>,
    bins: HashMap<String, String>,
}

fn hwpx(mut pkg: Pkg) -> Result<String, String> {
    let mut chars = HashMap::new();
    let mut paras = HashMap::new();
    if let Some(h) = pkg.xml("Contents/header.xml") {
        for cp in h.all("charPr") {
            let Some(id) = cp.attr("id") else { continue };
            let mut css = String::new();
            if let Some(ht) = cp.attr_f("height") {
                if (ht - 1000.0).abs() > 1.0 {
                    css.push_str(&format!("font-size:{:.1}pt;", ht / 100.0));
                }
            }
            if let Some(c) = cp.attr("textColor").and_then(hex_color) {
                if c != "#000000" {
                    css.push_str(&format!("color:{c};"));
                }
            }
            if cp.child("bold").is_some() {
                css.push_str("font-weight:700;");
            }
            if cp.child("italic").is_some() {
                css.push_str("font-style:italic;");
            }
            if cp.child("underline").map(|u| u.attr("type").unwrap_or("NONE") != "NONE").unwrap_or(false) {
                css.push_str("text-decoration:underline;");
            }
            if cp.child("strikeout").map(|u| !matches!(u.attr("shape"), Some("NONE") | None)).unwrap_or(false) {
                css.push_str("text-decoration:line-through;");
            }
            chars.insert(id.to_string(), CharPr { css });
        }
        for pp in h.all("paraPr") {
            let Some(id) = pp.attr("id") else { continue };
            let al = pp.find("align").and_then(|a| a.attr("horizontal")).unwrap_or("JUSTIFY");
            let css = match al {
                "CENTER" => "text-align:center;",
                "RIGHT" => "text-align:right;",
                "LEFT" => "text-align:left;",
                _ => "text-align:justify;",
            };
            let mut css = css.to_string();
            if let Some(l) = pp.find("left").and_then(|x| x.attr_f("value")) {
                if l > 0.0 {
                    css.push_str(&format!("margin-left:{:.0}px;", l / 75.0));
                }
            }
            paras.insert(id.to_string(), css);
        }
    }
    let mut bins = HashMap::new();
    let mut sections: Vec<String> = vec![];
    if let Some(m) = pkg.xml("Contents/content.hpf") {
        let mut hrefs = HashMap::new();
        for it in m.all("item") {
            if let (Some(id), Some(href)) = (it.attr("id"), it.attr("href")) {
                bins.insert(id.to_string(), href.to_string());
                hrefs.insert(id.to_string(), href.to_string());
            }
        }
        for r in m.all("itemref") {
            if let Some(h) = r.attr("idref").and_then(|i| hrefs.get(i)) {
                if h.contains("section") {
                    sections.push(h.clone());
                }
            }
        }
    }
    if sections.is_empty() {
        let mut s: Vec<String> = pkg
            .names
            .iter()
            .filter(|n| n.starts_with("Contents/section") && n.ends_with(".xml"))
            .cloned()
            .collect();
        s.sort_by_key(|n| n.trim_start_matches("Contents/section").trim_end_matches(".xml").parse::<u32>().unwrap_or(0));
        sections = s;
    }
    if sections.is_empty() {
        return Err("본문(section) 없음".into());
    }
    let mut hw = Hwpx { pkg, chars, paras, bins };
    let mut out = String::new();
    let (mut width, mut pad) = (794.0, 72.0);
    for (i, sp) in sections.iter().enumerate() {
        let path = if sp.starts_with("Contents/") { sp.clone() } else { format!("Contents/{}", sp.trim_start_matches("./")) };
        let path = if hw.pkg.names.iter().any(|n| n == &path) { path } else { sp.clone() };
        let Some(sec) = hw.pkg.xml(&path) else { continue };
        if i == 0 {
            if let Some(pp) = sec.find("pagePr") {
                if let Some(w) = pp.attr_f("width") {
                    width = (w / 75.0).clamp(400.0, 1600.0);
                }
                if let Some(l) = pp.child("margin").and_then(|m| m.attr_f("left")) {
                    pad = (l / 75.0).clamp(16.0, 160.0);
                }
            }
        }
        let root = sec.find("sec").unwrap_or(&sec);
        hw.blocks(root, &mut out);
        if i + 1 < sections.len() {
            out.push_str("<hr class=\"pagebreak\">");
        }
    }
    Ok(format!("<article class=\"page\" style=\"width:{width:.0}px;padding:{pad:.0}px\">{out}</article>"))
}

impl Hwpx {
    fn blocks(&mut self, node: &XNode, out: &mut String) {
        for el in node.elems() {
            if el.name == "p" {
                self.para(el, out);
            }
        }
    }

    fn para(&mut self, p: &XNode, out: &mut String) {
        let pcss = p.attr("paraPrIDRef").and_then(|i| self.paras.get(i)).cloned().unwrap_or_default();
        let mut inner = String::new();
        let mut after = String::new();
        for run in p.kids("run") {
            let rcss = run.attr("charPrIDRef").and_then(|i| self.chars.get(i)).map(|c| c.css.clone()).unwrap_or_default();
            let mut txt = String::new();
            for c in run.elems() {
                match c.name.as_str() {
                    "t" => {
                        for n in &c.children {
                            if n.is_text() {
                                txt.push_str(&esc(&n.text));
                            } else {
                                match n.name.as_str() {
                                    "tab" => txt.push_str("<span class=\"tab\"></span>"),
                                    "lineBreak" => txt.push_str("<br>"),
                                    "nbSpace" | "fwSpace" => txt.push_str("&nbsp;"),
                                    "hyphen" => txt.push('-'),
                                    _ => {}
                                }
                            }
                        }
                    }
                    "tbl" => self.table(c, &mut after),
                    "pic" => self.pic(c, &mut txt),
                    "equation" => {
                        let s = c.find("script").map(|s| s.text()).unwrap_or_default();
                        txt.push_str(&format!("<span class=\"math\">{}</span>", esc(&s)));
                    }
                    "rect" | "ellipse" | "polygon" | "container" | "curve" | "arc" => {
                        if let Some(sl) = c.find("drawText").and_then(|d| d.find("subList")) {
                            let mut b = String::new();
                            self.blocks(sl, &mut b);
                            after.push_str(&format!("<div class=\"textbox\">{b}</div>"));
                        }
                        for pic in c.all("pic") {
                            self.pic(pic, &mut txt);
                        }
                    }
                    _ => {}
                }
            }
            if !txt.is_empty() {
                if rcss.is_empty() {
                    inner.push_str(&txt);
                } else {
                    inner.push_str(&format!("<span style=\"{rcss}\">{txt}</span>"));
                }
            }
        }
        if !inner.is_empty() || after.is_empty() {
            out.push_str(&format!(
                "<p style=\"{pcss}\">{}</p>",
                if inner.trim().is_empty() { "&nbsp;" } else { &inner }
            ));
        }
        out.push_str(&after);
    }

    fn table(&mut self, tbl: &XNode, out: &mut String) {
        out.push_str("<table class=\"doc-table\">");
        for tr in tbl.kids("tr") {
            out.push_str("<tr>");
            for tc in tr.kids("tc") {
                let span = tc.child("cellSpan");
                let cs = span.and_then(|s| s.attr_f("colSpan")).unwrap_or(1.0) as u32;
                let rs = span.and_then(|s| s.attr_f("rowSpan")).unwrap_or(1.0) as u32;
                out.push_str(&format!(
                    "<td{}{}>",
                    if cs > 1 { format!(" colspan=\"{cs}\"") } else { String::new() },
                    if rs > 1 { format!(" rowspan=\"{rs}\"") } else { String::new() }
                ));
                if let Some(sl) = tc.child("subList") {
                    self.blocks(sl, out);
                }
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
    }

    fn pic(&mut self, pic: &XNode, out: &mut String) {
        let Some(id) = pic.find("img").and_then(|i| i.attr("binaryItemIDRef")) else { return };
        let Some(href) = self.bins.get(id).cloned() else { return };
        let w = pic
            .child("curSz")
            .or_else(|| pic.child("sz"))
            .and_then(|s| s.attr_f("width"))
            .map(|w| w / 75.0)
            .filter(|w| *w > 4.0);
        if let Some(uri) = self.pkg.data_uri(&href) {
            match w {
                Some(w) => out.push_str(&format!("<img src=\"{uri}\" alt=\"\" style=\"width:{w:.0}px\">")),
                None => out.push_str(&format!("<img src=\"{uri}\" alt=\"\">")),
            }
        }
    }
}

// ------------------------------------------------------------------ HWP 5.x (binary)

fn hwp(path: &Path, lang: &str) -> Result<String, String> {
    let mut comp = cfb::open(path).map_err(|e| format!("HWP: {e}"))?;
    let mut header = Vec::new();
    comp.open_stream("/FileHeader")
        .map_err(|e| e.to_string())?
        .read_to_end(&mut header)
        .map_err(|e| e.to_string())?;
    if header.len() < 40 || !header.starts_with(b"HWP Document File") {
        return Err("HWP 서명 불일치".into());
    }
    let props = u32::from_le_bytes([header[36], header[37], header[38], header[39]]);
    let compressed = props & 1 != 0;
    if props & 2 != 0 || props & 4 != 0 {
        return Err(tr(lang, "encrypted").into());
    }
    let mut out = String::new();
    let mut found = false;
    for i in 0..256 {
        let sp = format!("/BodyText/Section{i}");
        if !comp.is_stream(&sp) {
            break;
        }
        found = true;
        let mut raw = Vec::new();
        comp.open_stream(&sp).map_err(|e| e.to_string())?.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let data = if compressed {
            let mut d = Vec::new();
            flate2::read::DeflateDecoder::new(&raw[..]).read_to_end(&mut d).map_err(|e| e.to_string())?;
            d
        } else {
            raw
        };
        let mut pos = 0usize;
        while pos + 4 <= data.len() {
            let h = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
            pos += 4;
            let tag = h & 0x3ff;
            let level = (h >> 10) & 0x3ff;
            let mut size = (h >> 20) as usize;
            if size == 0xfff {
                if pos + 4 > data.len() {
                    break;
                }
                size = u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
                pos += 4;
            }
            if pos + size > data.len() {
                break;
            }
            if tag == 67 {
                let t = hwp_para_text(&data[pos..pos + size]);
                let cls = if level > 0 { " class=\"nested\"" } else { "" };
                if t.trim().is_empty() {
                    out.push_str(&format!("<p{cls}>&nbsp;</p>"));
                } else {
                    out.push_str(&format!("<p{cls}>{}</p>", esc(&t).replace('\t', "<span class=\"tab\"></span>").replace('\n', "<br>")));
                }
            }
            pos += size;
        }
        out.push_str("<hr class=\"pagebreak\">");
    }
    if !found {
        // Fallback: preview text
        let mut raw = Vec::new();
        if comp.open_stream("/PrvText").and_then(|mut s| s.read_to_end(&mut raw)).is_ok() {
            let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let s = String::from_utf16_lossy(&u);
            for line in s.split(['\r', '\n']) {
                out.push_str(&format!("<p>{}</p>", esc(line)));
            }
        } else {
            return Err("본문 없음".into());
        }
    }
    Ok(format!(
        "<div class=\"v-note\">{}</div><article class=\"page\" style=\"width:794px;padding:72px\">{out}</article>",
        esc(tr(lang, "hwpnote"))
    ))
}

fn hwp_para_text(d: &[u8]) -> String {
    let u: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let mut s = String::new();
    let mut i = 0;
    while i < u.len() {
        let c = u[i];
        if c < 32 {
            match c {
                9 => {
                    s.push('\t');
                    i += 8;
                    continue;
                }
                10 => s.push('\n'),
                13 => {}
                24..=31 | 0 => {
                    if c == 30 || c == 31 {
                        s.push(' ');
                    }
                }
                1..=8 | 11 | 12 | 14..=23 => {
                    i += 8;
                    continue;
                }
                _ => {}
            }
            i += 1;
            continue;
        }
        // surrogate pairs
        if (0xD800..0xDC00).contains(&c) && i + 1 < u.len() {
            s.push_str(&String::from_utf16_lossy(&u[i..i + 2]));
            i += 2;
            continue;
        }
        if let Some(ch) = char::from_u32(c as u32) {
            s.push(ch);
        }
        i += 1;
    }
    s
}

// ------------------------------------------------------------------ XLSX

fn col_index(r: &str) -> usize {
    let mut n = 0usize;
    for ch in r.chars() {
        if ch.is_ascii_alphabetic() {
            n = n * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else {
            break;
        }
    }
    n.saturating_sub(1)
}

fn col_name(mut i: usize) -> String {
    let mut s = Vec::new();
    i += 1;
    while i > 0 {
        let r = (i - 1) % 26;
        s.push((b'A' + r as u8) as char);
        i = (i - 1) / 26;
    }
    s.iter().rev().collect()
}

fn xlsx(mut pkg: Pkg) -> Result<String, String> {
    let wb = pkg.xml("xl/workbook.xml").ok_or("xl/workbook.xml 없음")?;
    let rels = pkg.rels("xl/workbook.xml");
    let mut shared: Vec<String> = vec![];
    if let Some(ss) = pkg.xml("xl/sharedStrings.xml") {
        if let Some(sst) = ss.find("sst") {
            for si in sst.kids("si") {
                let mut s = String::new();
                for c in si.elems() {
                    match c.name.as_str() {
                        "t" => s.push_str(&c.text()),
                        "r" => {
                            if let Some(t) = c.child("t") {
                                s.push_str(&t.text())
                            }
                        }
                        _ => {}
                    }
                }
                shared.push(s);
            }
        }
    }
    let sheets: Vec<(String, String)> = wb
        .all("sheet")
        .iter()
        .filter_map(|s| {
            let name = s.attr("name")?.to_string();
            let (t, _) = rels.get(s.attr("r:id")?)?;
            Some((name, t.clone()))
        })
        .collect();
    if sheets.is_empty() {
        return Err("시트 없음".into());
    }
    let mut tabs = String::from("<nav class=\"sheet-tabs\">");
    let mut body = String::new();
    for (i, (name, path)) in sheets.iter().enumerate() {
        tabs.push_str(&format!(
            "<button class=\"sheet-tab{}\" data-sheet=\"{i}\">{}</button>",
            if i == 0 { " active" } else { "" },
            esc(name)
        ));
        let Some(x) = pkg.xml(path) else { continue };
        let mut grid: Vec<Vec<String>> = vec![];
        let mut max_c = 0usize;
        if let Some(sd) = x.find("sheetData") {
            for (ri, row) in sd.kids("row").enumerate() {
                let rn = row.attr_f("r").map(|r| r as usize - 1).unwrap_or(ri);
                if rn >= 3000 {
                    break;
                }
                for (ci, c) in row.kids("c").enumerate() {
                    let col = c.attr("r").map(col_index).unwrap_or(ci);
                    if col >= 80 {
                        continue;
                    }
                    let v = c.child("v").map(|v| v.text()).unwrap_or_default();
                    let val = match c.attr("t") {
                        Some("s") => v.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()).unwrap_or_default(),
                        Some("inlineStr") => c.find("is").map(|i| i.text()).unwrap_or_default(),
                        Some("b") => if v == "1" { "TRUE".into() } else { "FALSE".into() },
                        _ => v,
                    };
                    if val.is_empty() {
                        continue;
                    }
                    while grid.len() <= rn {
                        grid.push(vec![]);
                    }
                    let r = &mut grid[rn];
                    while r.len() <= col {
                        r.push(String::new());
                    }
                    r[col] = val;
                    max_c = max_c.max(col + 1);
                }
            }
        }
        let mut t = String::from("<table class=\"xl\"><thead><tr><th></th>");
        for c in 0..max_c.max(1) {
            t.push_str(&format!("<th>{}</th>", col_name(c)));
        }
        t.push_str("</tr></thead><tbody>");
        for (ri, row) in grid.iter().enumerate() {
            t.push_str(&format!("<tr><th>{}</th>", ri + 1));
            for c in 0..max_c.max(1) {
                let v = row.get(c).map(String::as_str).unwrap_or("");
                let num = !v.is_empty() && v.parse::<f64>().is_ok();
                t.push_str(&format!("<td{}>{}</td>", if num { " class=\"num\"" } else { "" }, esc(v)));
            }
            t.push_str("</tr>");
        }
        t.push_str("</tbody></table>");
        body.push_str(&format!(
            "<section class=\"sheet\" data-sheet=\"{i}\"{}>{t}</section>",
            if i == 0 { "" } else { " hidden" }
        ));
    }
    tabs.push_str("</nav>");
    Ok(format!("{tabs}<div class=\"sheets\">{body}</div>"))
}

// ------------------------------------------------------------------ text

pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).to_string();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (s, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return s.to_string();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (s, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return s.to_string();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (s, _, _) = encoding_rs::EUC_KR.decode(bytes);
            s.to_string()
        }
    }
}

fn parse_csv(s: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut cur = String::new();
    let mut q = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if q {
            if c == '"' {
                if it.peek() == Some(&'"') {
                    cur.push('"');
                    it.next();
                } else {
                    q = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            q = true;
        } else if c == sep {
            row.push(std::mem::take(&mut cur));
        } else if c == '\n' {
            row.push(std::mem::take(&mut cur));
            rows.push(std::mem::take(&mut row));
            if rows.len() >= 5000 {
                break;
            }
        } else if c != '\r' {
            cur.push(c);
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(cur);
        rows.push(row);
    }
    rows
}

fn text(path: &Path, ext: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 20 * 1024 * 1024 {
        return Err("20MB보다 큰 텍스트 파일은 열 수 없습니다.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let s = decode_text(&bytes);
    if ext == "csv" || ext == "tsv" {
        let rows = parse_csv(&s, if ext == "tsv" { '\t' } else { ',' });
        let mut t = String::from("<div class=\"sheets\"><section class=\"sheet\"><table class=\"xl\"><tbody>");
        for (i, r) in rows.iter().enumerate() {
            t.push_str(&format!("<tr><th>{}</th>", i + 1));
            for c in r {
                t.push_str(&format!("<td>{}</td>", esc(c)));
            }
            t.push_str("</tr>");
        }
        t.push_str("</tbody></table></section></div>");
        return Ok(t);
    }
    Ok(format!("<pre class=\"text-view\">{}</pre>", esc(&s)))
}
