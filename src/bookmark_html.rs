use std::cell::RefCell;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer,
};
use html5ever::tokenizer::states::RawKind;

use crate::store::BmNode;
use crate::util::now_ms;

#[derive(Default)]
struct Parser {
    recognized: bool,
    too_deep: bool,
    lists: Vec<(bool, Vec<BmNode>)>,
    entry: Option<BmNode>,
    entry_is_bar: bool,
    personal_toolbar_idx: Option<usize>,
    folder_list_pending: bool,
    links: usize,
}

impl Parser {
    fn finish_entry(&mut self) {
        let Some(mut entry) = self.entry.take() else { return };
        let is_bar = std::mem::take(&mut self.entry_is_bar);
        entry.title = entry.title.trim().to_string();
        self.folder_list_pending = entry.kind == "folder";
        if !self.folder_list_pending {
            if entry.title.is_empty() {
                entry.title = entry.url.clone();
            }
            self.links += 1;
        }
        let is_top = self.lists.len() == 2;
        let target = &mut self.lists.last_mut().unwrap().1;
        if is_bar && is_top && self.personal_toolbar_idx.is_none() {
            self.personal_toolbar_idx = Some(target.len());
        }
        target.push(entry);
    }

    fn close_list(&mut self) {
        if self.lists.len() <= 1 {
            return;
        }
        let (belongs_to_folder, nodes) = self.lists.pop().unwrap();
        let siblings = &mut self.lists.last_mut().unwrap().1;
        if belongs_to_folder {
            siblings.last_mut().unwrap().children = nodes;
        } else {
            siblings.extend(nodes);
        }
    }

    fn start_entry(&mut self, tag: &Tag, folder: bool) {
        let attr = |name: &str| {
            tag.attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value)
        };
        let url = if folder {
            ""
        } else {
            let Some(url) = attr("href").map(str::trim) else { return };
            let Ok(parsed) = url::Url::parse(url) else { return };
            if matches!(parsed.scheme(), "chrome" | "whale") && parsed.host_str() == Some("newtab") {
                "rub://newtab"
            } else if matches!(parsed.scheme(), "http" | "https" | "ftp" | "file") {
                url
            } else {
                return;
            }
        };
        self.entry_is_bar = folder
            && attr("personal_toolbar_folder")
                .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
        self.entry = Some(BmNode {
            kind: if folder { "folder" } else { "url" }.into(),
            url: url.into(),
            added: attr("add_date")
                .and_then(|date| date.parse::<u64>().ok())
                .and_then(|seconds| seconds.checked_mul(1000))
                .unwrap_or_else(now_ms),
            ..BmNode::default()
        });
    }
}

struct Sink(RefCell<Parser>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut parser = self.0.borrow_mut();
        match token {
            Token::DoctypeToken(doctype) => {
                parser.recognized |= doctype.name.as_deref() == Some("netscape-bookmark-file-1");
            }
            Token::TagToken(tag) if parser.recognized && !parser.too_deep => {
                let name: &str = &tag.name;
                match (tag.kind, name) {
                    (TagKind::StartTag, "script") => return TokenSinkResult::RawData(RawKind::ScriptData),
                    (TagKind::StartTag, "iframe" | "style" | "xmp" | "noembed" | "noframes") => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    (TagKind::StartTag, "title" | "textarea") => return TokenSinkResult::RawData(RawKind::Rcdata),
                    (TagKind::StartTag, "plaintext") => return TokenSinkResult::Plaintext,
                    (TagKind::StartTag, "dl") => {
                        parser.finish_entry();
                        if parser.lists.len() == 65 {
                            parser.too_deep = true;
                        } else {
                            let folder = std::mem::take(&mut parser.folder_list_pending);
                            parser.lists.push((folder, Vec::new()));
                        }
                    }
                    (TagKind::EndTag, "dl") => {
                        parser.finish_entry();
                        parser.close_list();
                        parser.folder_list_pending = false;
                    }
                    (TagKind::StartTag, "dt" | "dd" | "a" | "h3") => {
                        parser.finish_entry();
                        parser.folder_list_pending = false;
                        if parser.lists.len() > 1 && matches!(name, "a" | "h3") {
                            parser.start_entry(&tag, name == "h3");
                        }
                    }
                    (TagKind::EndTag, "a" | "h3" | "dt" | "dd") => parser.finish_entry(),
                    _ => {}
                }
            }
            Token::CharacterTokens(text) => {
                if let Some(entry) = &mut parser.entry {
                    entry.title.push_str(&text);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn is_bar_folder_name(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    matches!(
        t.as_str(),
        "북마크바" | "북마크 바" | "즐겨찾기 모음" | "즐겨찾기 바"
            | "bookmarks bar" | "favorites bar" | "bookmarks toolbar" | "bookmark bar"
    )
}

fn parse_raw(html: &str) -> Option<(Vec<BmNode>, usize, Option<usize>)> {
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html.trim_start_matches('\u{feff}')));
    let parser = Parser { lists: vec![(false, Vec::new())], ..Parser::default() };
    let tokenizer = Tokenizer::new(Sink(RefCell::new(parser)), Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let mut parser = tokenizer.sink.0.into_inner();
    if !parser.recognized || parser.too_deep {
        return None;
    }
    parser.finish_entry();
    while parser.lists.len() > 1 {
        parser.close_list();
    }
    Some((parser.lists.pop().unwrap().1, parser.links, parser.personal_toolbar_idx))
}

#[allow(dead_code)]
pub fn parse(html: &str) -> Option<(Vec<BmNode>, usize)> {
    let (nodes, links, _) = parse_raw(html)?;
    Some((nodes, links))
}

pub fn parse_split(html: &str) -> Option<crate::store::ImportedBookmarks> {
    let (mut nodes, count, toolbar_idx) = parse_raw(html)?;
    let bar_idx = toolbar_idx
        .filter(|&i| nodes.get(i).is_some_and(|n| n.kind == "folder"))
        .or_else(|| nodes.iter().position(|n| n.kind == "folder" && is_bar_folder_name(&n.title)));
    let (mut bar, mut other) = if let Some(idx) = bar_idx {
        let bar_folder = nodes.remove(idx);
        (bar_folder.children, nodes)
    } else {
        (nodes, Vec::new())
    };
    if bar.is_empty() && !other.is_empty() {
        bar = std::mem::take(&mut other);
    }
    Some(crate::store::ImportedBookmarks { bar, other, count })
}

pub fn export(bar: &BmNode, other: &BmNode) -> String {
    fn write_children(out: &mut String, nodes: &[BmNode], indent: usize) {
        let pad = "    ".repeat(indent);
        for n in nodes {
            let secs = n.added / 1000;
            if n.kind == "folder" {
                out.push_str(&format!("{pad}<DT><H3 ADD_DATE=\"{secs}\">{}</H3>\n{pad}<DL><p>\n", crate::util::esc(&n.title)));
                write_children(out, &n.children, indent + 1);
                out.push_str(&format!("{pad}</DL><p>\n"));
            } else {
                out.push_str(&format!(
                    "{pad}<DT><A HREF=\"{}\" ADD_DATE=\"{secs}\">{}</A>\n",
                    crate::util::esc(&n.url),
                    crate::util::esc(&n.title)
                ));
            }
        }
    }
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- This is an automatically generated file.\n\
              It will be read and overwritten.\n\
              DO NOT EDIT! -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n\
         <H1>Bookmarks</H1>\n\
         <DL><p>\n",
    );
    let bar_secs = bar.added / 1000;
    out.push_str(&format!(
        "    <DT><H3 ADD_DATE=\"{bar_secs}\" PERSONAL_TOOLBAR_FOLDER=\"true\">{}</H3>\n    <DL><p>\n",
        crate::util::esc(&bar.title)
    ));
    write_children(&mut out, &bar.children, 2);
    out.push_str("    </DL><p>\n");
    write_children(&mut out, &other.children, 1);
    out.push_str("</DL><p>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::{export, parse};
    use crate::store::BmNode;

    #[test]
    fn whale_style_html_preserves_folders_titles_urls_and_dates() {
        let (nodes, count) = parse(r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
          <META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
          <DL><p>
            <DT><H3>북마크 &amp; 읽기</H3>
            <DL><p>
              <DT><H3>하위 폴더</H3>
              <DL><p><DT><A HREF="https://example.org/?a=1&amp;b=2" ADD_DATE="123">제목 &gt; 1</A></DL><p>
              <DT><A HREF="javascript:alert(1)">무시</A>
              <script>"<a href='https://example.org/ignored'>ignored</a>"</script>
              <DT><H3>빈 폴더</H3><DL><p></DL><p>
            </DL><p>
            <DT><A href='https://example.org/other'>다른 북마크</A>
            <DT><A href='chrome://newtab/'>새 탭</A>
          </DL><p>"#).unwrap();

        assert_eq!(count, 3);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].title, "북마크 & 읽기");
        assert_eq!(nodes[0].children.len(), 2);
        let link = &nodes[0].children[0].children[0];
        assert_eq!(link.title, "제목 > 1");
        assert_eq!(link.url, "https://example.org/?a=1&b=2");
        assert_eq!(link.added, 123_000);
        assert!(nodes[0].children[1].children.is_empty());
        assert_eq!(nodes[2].url, "rub://newtab");
        assert!(parse("<dl><a href='https://example.org'>Fake</a></dl>").is_none());
    }

    #[test]
    fn bookmark_html_export_roundtrips_cleanly() {
        let mut bar = BmNode::folder(1, "북마크바");
        bar.children.push(BmNode {
            id: 11,
            kind: "url".into(),
            title: "Example & Co".into(),
            url: "https://example.org/?x=1&y=2".into(),
            added: 1_700_000_000_000,
            ..Default::default()
        });
        let mut other = BmNode::folder(2, "기타 북마크");
        let mut sub = BmNode::folder(12, "읽을거리");
        sub.children.push(BmNode {
            id: 13,
            kind: "url".into(),
            title: "Rust <Docs>".into(),
            url: "https://doc.rust-lang.org/".into(),
            added: 1_700_000_123_000,
            ..Default::default()
        });
        other.children.push(sub);
        let html = export(&bar, &other);
        let (nodes, count) = parse(&html).expect("valid exported html");
        assert_eq!(count, 2);
        assert_eq!(nodes[0].title, "북마크바");
        assert_eq!(nodes[0].children[0].title, "Example & Co");
        assert_eq!(nodes[0].children[0].url, "https://example.org/?x=1&y=2");
        assert_eq!(nodes[1].title, "읽을거리");
        assert_eq!(nodes[1].children[0].title, "Rust <Docs>");

        let split = super::parse_split(&html).expect("split parse");
        assert_eq!(split.count, 2);
        assert_eq!(split.bar.len(), 1);
        assert_eq!(split.bar[0].title, "Example & Co");
        assert_eq!(split.other.len(), 1);
        assert_eq!(split.other[0].title, "읽을거리");
    }

    #[test]
    fn html_without_toolbar_folder_imports_directly_into_bar() {
        let split = super::parse_split(r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
          <DL><p>
            <DT><A HREF="https://naver.com/">Naver</A>
            <DT><H3>Work</H3><DL><p><DT><A HREF="https://github.com/">GitHub</A></DL><p>
          </DL><p>"#).unwrap();
        assert_eq!(split.count, 2);
        assert_eq!(split.bar.len(), 2);
        assert!(split.other.is_empty());
        assert_eq!(split.bar[0].title, "Naver");
        assert_eq!(split.bar[1].title, "Work");
    }
}
