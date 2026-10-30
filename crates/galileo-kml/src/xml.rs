//! Minimal XML DOM used as the intermediate representation for KML.
//!
//! Unknown KML elements are kept as [`Element`] trees so that files round-trip without loss.

use std::fmt::Write as _;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::KmlError;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Element {
    /// Qualified name as written in the source (e.g. `Placemark`, `gx:Track`).
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
    CData(String),
}

/// Namespace prefixes treated as the plain KML namespace.
fn is_kml_prefix(p: &str) -> bool {
    p.is_empty() || p == "kml"
}

impl Element {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attrs: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn with_text(name: impl Into<String>, text: impl Into<String>) -> Self {
        let mut e = Self::new(name);
        e.children.push(Node::Text(text.into()));
        e
    }

    pub fn prefix(&self) -> &str {
        self.name.split_once(':').map(|(p, _)| p).unwrap_or("")
    }

    pub fn local(&self) -> &str {
        self.name
            .split_once(':')
            .map(|(_, l)| l)
            .unwrap_or(&self.name)
    }

    /// True when this is the KML element `local` (no prefix or `kml:`).
    pub fn is(&self, local: &str) -> bool {
        self.local() == local && is_kml_prefix(self.prefix())
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    /// First child KML element with the given local name.
    pub fn child(&self, local: &str) -> Option<&Element> {
        self.elements().find(|e| e.is(local))
    }

    /// First child with the given local name in any namespace (e.g. `altitudeMode` / `gx:altitudeMode`).
    pub fn child_any_ns(&self, local: &str) -> Option<&Element> {
        self.elements().find(|e| e.local() == local)
    }

    pub fn child_text(&self, local: &str) -> Option<String> {
        self.child(local).map(|e| e.text())
    }

    /// Concatenated text and CDATA content, trimmed.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            match n {
                Node::Text(t) | Node::CData(t) => s.push_str(t),
                Node::Element(_) => {}
            }
        }
        s.trim().to_string()
    }

    pub fn push(&mut self, e: Element) {
        self.children.push(Node::Element(e));
    }

    pub fn push_text(&mut self, name: &str, text: impl Into<String>) {
        self.push(Element::with_text(name, text));
    }

    /// Serialize with two-space indentation.
    pub fn write_to(&self, out: &mut String, depth: usize) {
        let pad = "  ".repeat(depth);
        let _ = write!(out, "{pad}<{}", self.name);
        for (k, v) in &self.attrs {
            let _ = write!(out, " {k}=\"{}\"", escape_attr(v));
        }
        if self.children.is_empty() {
            out.push_str("/>\n");
            return;
        }
        let only_elements = self.children.iter().all(|n| matches!(n, Node::Element(_)));
        if only_elements {
            out.push_str(">\n");
            for c in self.elements() {
                c.write_to(out, depth + 1);
            }
            let _ = writeln!(out, "{pad}</{}>", self.name);
        } else {
            out.push('>');
            for n in &self.children {
                match n {
                    Node::Text(t) => out.push_str(&escape_text(t)),
                    Node::CData(t) => write_cdata(out, t),
                    Node::Element(e) => {
                        let mut inner = String::new();
                        e.write_to(&mut inner, 0);
                        out.push_str(inner.trim_end());
                    }
                }
            }
            let _ = writeln!(out, "</{}>", self.name);
        }
    }
}

fn write_cdata(out: &mut String, t: &str) {
    out.push_str("<![CDATA[");
    out.push_str(&t.replace("]]>", "]]]]><![CDATA[>"));
    out.push_str("]]>");
}

pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn escape_attr(s: &str) -> String {
    escape_text(s).replace('"', "&quot;")
}

fn resolve_entity(name: &str) -> Option<String> {
    let s = match name {
        "lt" => "<",
        "gt" => ">",
        "amp" => "&",
        "apos" => "'",
        "quot" => "\"",
        "nbsp" => "\u{a0}",
        _ => {
            let code = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                name.strip_prefix('#')?.parse().ok()?
            };
            return char::from_u32(code).map(String::from);
        }
    };
    Some(s.to_string())
}

fn append_text(parent: &mut Element, text: &str) {
    if let Some(Node::Text(t)) = parent.children.last_mut() {
        t.push_str(text);
    } else {
        parent.children.push(Node::Text(text.to_string()));
    }
}

/// Parse an XML document and return its root element.
pub fn parse(src: &str) -> Result<Element, KmlError> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut reader = Reader::from_str(src);
    let mut stack: Vec<Element> = vec![Element::new("#document")];
    let err = |r: &Reader<&[u8]>, e: &dyn std::fmt::Display| {
        KmlError::Xml(format!("at byte {}: {e}", r.buffer_position()))
    };
    loop {
        let ev = reader.read_event().map_err(|e| err(&reader, &e))?;
        match ev {
            Event::Start(s) => {
                stack.push(start_element(&s).map_err(|e| err(&reader, &e))?);
            }
            Event::Empty(s) => {
                let e = start_element(&s).map_err(|e| err(&reader, &e))?;
                stack.last_mut().unwrap().push(e);
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err(err(&reader, &"unbalanced end tag"));
                }
                let mut e = stack.pop().unwrap();
                strip_whitespace_nodes(&mut e);
                stack.last_mut().unwrap().push(e);
            }
            Event::Text(t) => {
                let raw = t.xml10_content();
                let s = quick_xml::escape::unescape(&raw)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| raw.into_owned());
                append_text(stack.last_mut().unwrap(), &s);
            }
            Event::GeneralRef(r) => {
                let name: &str = &r;
                let s = resolve_entity(name).unwrap_or_else(|| format!("&{name};"));
                append_text(stack.last_mut().unwrap(), &s);
            }
            Event::CData(c) => {
                let s: &str = c.as_ref();
                stack
                    .last_mut()
                    .unwrap()
                    .children
                    .push(Node::CData(s.to_string()));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        // Be lenient with truncated documents: close everything that is open.
        while stack.len() > 1 {
            let e = stack.pop().unwrap();
            stack.last_mut().unwrap().push(e);
        }
    }
    let doc = stack.pop().unwrap();
    doc.elements().next().cloned().ok_or(KmlError::NoRoot)
}

fn start_element(s: &quick_xml::events::BytesStart) -> Result<Element, quick_xml::Error> {
    let name = s.name().0.to_string();
    let mut e = Element::new(name);
    for a in s.attributes().with_checks(false) {
        let a = a.map_err(quick_xml::Error::from)?;
        let v = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| a.value.to_string());
        e.attrs.push((a.key.0.to_string(), v));
    }
    Ok(e)
}

/// Drop whitespace-only text nodes in elements that also contain child elements.
fn strip_whitespace_nodes(e: &mut Element) {
    if e.children.iter().any(|n| matches!(n, Node::Element(_))) {
        e.children
            .retain(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_write() {
        let src = r#"<?xml version="1.0"?><a x="1&amp;2"><b>t &lt; u</b><gx:c/><d><![CDATA[<i>hi</i>]]></d></a>"#;
        let e = parse(src).unwrap();
        assert_eq!(e.attr("x"), Some("1&2"));
        assert_eq!(e.child_text("b").unwrap(), "t < u");
        assert!(e.child("c").is_none());
        assert!(e.child_any_ns("c").is_some());
        assert_eq!(e.child_text("d").unwrap(), "<i>hi</i>");
        let mut out = String::new();
        e.write_to(&mut out, 0);
        let again = parse(&out).unwrap();
        assert_eq!(e, again);
    }
}
