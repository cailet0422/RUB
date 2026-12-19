//! Tiny DOM on top of quick-xml, good enough for OOXML / OWPML documents.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

#[derive(Debug, Default, Clone)]
pub struct XNode {
    /// Local element name without prefix; `#text` for text nodes.
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XNode>,
    pub text: String,
}

impl XNode {
    pub fn attr(&self, key: &str) -> Option<&str> {
        if let Some((_, v)) = self.attrs.iter().find(|(k, _)| k == key) {
            return Some(v.as_str());
        }
        if !key.contains(':') {
            return self
                .attrs
                .iter()
                .find(|(k, _)| k.rsplit(':').next() == Some(key))
                .map(|(_, v)| v.as_str());
        }
        None
    }
    pub fn attr_f(&self, key: &str) -> Option<f64> {
        self.attr(key).and_then(|v| v.trim().parse::<f64>().ok())
    }
    pub fn child(&self, name: &str) -> Option<&XNode> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn kids<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XNode> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub fn elems(&self) -> impl Iterator<Item = &XNode> {
        self.children.iter().filter(|c| c.name != "#text")
    }
    pub fn path(&self, names: &[&str]) -> Option<&XNode> {
        let mut n = self;
        for nm in names {
            n = n.child(nm)?;
        }
        Some(n)
    }
    /// Depth-first search for the first descendant (or self) named `name`.
    pub fn find(&self, name: &str) -> Option<&XNode> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(name))
    }
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a XNode>) {
        if self.name == name {
            out.push(self);
        }
        for c in &self.children {
            c.find_all(name, out);
        }
    }
    pub fn all(&self, name: &str) -> Vec<&XNode> {
        let mut v = vec![];
        self.find_all(name, &mut v);
        v
    }
    pub fn is_text(&self) -> bool {
        self.name == "#text"
    }
    /// Concatenated text of all descendants.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }
    fn collect_text(&self, s: &mut String) {
        if self.is_text() {
            s.push_str(&self.text);
        }
        for c in &self.children {
            c.collect_text(s);
        }
    }
    /// Text of direct `#text` children only.
    pub fn own_text(&self) -> String {
        self.children.iter().filter(|c| c.is_text()).map(|c| c.text.as_str()).collect()
    }
}

fn local(qname: &str) -> String {
    let s = qname;
    match s.rsplit_once(':') {
        Some((_, l)) => l.to_string(),
        None => s.to_string(),
    }
}

fn node_from(e: &BytesStart) -> XNode {
    let mut n = XNode { name: local(e.name().as_ref()), ..Default::default() };
    for a in e.attributes().flatten() {
        let k = a.key.as_ref().to_string();
        let v = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(|c| c.to_string())
            .unwrap_or_else(|_| a.value.to_string());
        n.attrs.push((k, v));
    }
    n
}

fn push_text(parent: &mut XNode, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(last) = parent.children.last_mut() {
        if last.is_text() {
            last.text.push_str(s);
            return;
        }
    }
    parent.children.push(XNode { name: "#text".into(), text: s.to_string(), ..Default::default() });
}

pub fn parse(s: &str) -> XNode {
    let mut reader = Reader::from_str(s);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<XNode> = vec![XNode { name: "#root".into(), ..Default::default() }];
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => stack.push(node_from(&e)),
            Ok(Event::Empty(e)) => {
                let n = node_from(&e);
                stack.last_mut().unwrap().children.push(n);
            }
            Ok(Event::End(_)) => {
                if stack.len() > 1 {
                    let n = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(n);
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.xml10_content();
                push_text(stack.last_mut().unwrap(), &s);
            }
            Ok(Event::CData(t)) => {
                let s = t.into_inner().to_string();
                push_text(stack.last_mut().unwrap(), &s);
            }
            Ok(Event::GeneralRef(r)) => {
                let s = match r.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => match r.xml10_content().as_ref() {
                        "amp" => "&".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "quot" => "\"".into(),
                        "apos" => "'".into(),
                        "nbsp" => "\u{a0}".into(),
                        _ => String::new(),
                    },
                };
                push_text(stack.last_mut().unwrap(), &s);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        let n = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(n);
    }
    stack.pop().unwrap()
}
