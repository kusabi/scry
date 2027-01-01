//! A small XML tree that remembers the original text of every node.

use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct NodeId(u32);

impl NodeId {
    /// For those who only keep numbers.
    pub fn number(self) -> u32 {
        self.0
    }

    /// It may be of nothing: see `Document::attached`.
    pub fn from_number(number: u32) -> NodeId {
        NodeId(number)
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Element {
        name: String,
        /// The whole start tag as written, `<a b="c">` or `<a/>`.
        open: String,
        /// The end tag as written, empty for a self-closing element.
        close: String,
    },
    /// Character data, still escaped.
    Text(String),
    CData(String),
    /// Comments, processing instructions, doctype.
    Other(String),
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

#[derive(Clone, Debug)]
pub struct Document {
    /// Shared with the copies for undo, until one of them changes.
    nodes: Vec<Arc<Node>>,
    top: Vec<NodeId>,
    root: NodeId,
    newline: &'static str,
    bom: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

impl Document {
    pub fn parse(source: &str) -> Result<Self, ParseError> {
        let bom = source.starts_with('\u{feff}');
        let src = source.trim_start_matches('\u{feff}');
        let err = |at: usize, message: String| ParseError {
            line: src.as_bytes()[..at.min(src.len())].iter().filter(|b| **b == b'\n').count() + 1,
            message,
        };
        let mut doc = Document {
            nodes: Vec::new(),
            top: Vec::new(),
            root: NodeId(0),
            newline: if src.contains("\r\n") || !src.contains('\n') { "\r\n" } else { "\n" },
            bom,
        };
        let mut root = None;
        let mut stack: Vec<NodeId> = Vec::new();
        let mut at = 0;
        while at < src.len() {
            let rest = &src[at..];
            let until = |mark: &str, what: &str| {
                rest.find(mark).map(|i| i + mark.len()).ok_or_else(|| err(at, format!("unclosed {what}")))
            };
            let (kind, len, opens) = if !rest.starts_with('<') {
                let len = rest.find('<').unwrap_or(rest.len());
                if stack.is_empty() && !rest[..len].trim().is_empty() {
                    return Err(err(at, "text outside the root element".into()));
                }
                (Kind::Text(rest[..len].into()), len, false)
            } else if rest.starts_with("<!--") {
                let len = until("-->", "comment")?;
                (Kind::Other(rest[..len].into()), len, false)
            } else if rest.starts_with("<![CDATA[") {
                let len = until("]]>", "CDATA")?;
                (Kind::CData(rest[..len].into()), len, false)
            } else if rest.starts_with("<?") {
                let len = until("?>", "processing instruction")?;
                (Kind::Other(rest[..len].into()), len, false)
            } else if rest.starts_with("<!") {
                let len = until(">", "declaration")?;
                (Kind::Other(rest[..len].into()), len, false)
            } else if rest.starts_with("</") {
                let len = until(">", "end tag")?;
                let name = rest[2..len - 1].trim();
                let id = stack.pop().ok_or_else(|| err(at, format!("</{name}> closes nothing")))?;
                match &mut doc.node_mut(id).kind {
                    Kind::Element { name: open, close, .. } if open == name => *close = rest[..len].into(),
                    Kind::Element { name: open, .. } => {
                        return Err(err(at, format!("<{open}> is closed by </{name}>")));
                    }
                    _ => unreachable!("only elements are on the stack"),
                }
                at += len;
                continue;
            } else {
                let len = tag_len(rest).ok_or_else(|| err(at, "unclosed tag".into()))?;
                let open = &rest[..len];
                let name = tag_name(open);
                if name.is_empty() {
                    return Err(err(at, "a tag without a name".into()));
                }
                let kind = Kind::Element { name: name.into(), open: open.into(), close: String::new() };
                (kind, len, !open.ends_with("/>"))
            };
            let is_element = matches!(kind, Kind::Element { .. });
            let id = doc.push(kind);
            match stack.last() {
                Some(&parent) => {
                    doc.node_mut(id).parent = Some(parent);
                    doc.node_mut(parent).children.push(id);
                }
                None => {
                    if is_element && root.replace(id).is_some() {
                        return Err(err(at, "more than one root element".into()));
                    }
                    doc.top.push(id);
                }
            }
            if opens {
                stack.push(id);
            }
            at += len;
        }
        if let Some(open) = stack.last() {
            return Err(err(src.len(), format!("<{}> is never closed", doc.name(*open))));
        }
        doc.root = root.ok_or_else(|| err(0, "no root element".into()))?;
        Ok(doc)
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        for id in &self.top {
            self.write_node(*id, &mut out);
        }
        out
    }

    /// The exact text of one node and everything in it.
    pub fn write_one(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.write_node(id, &mut out);
        out
    }

    fn write_node(&self, id: NodeId, out: &mut String) {
        let node = self.node(id);
        match &node.kind {
            Kind::Text(raw) | Kind::CData(raw) | Kind::Other(raw) => out.push_str(raw),
            Kind::Element { open, close, .. } => {
                out.push_str(open);
                for child in &node.children {
                    self.write_node(*child, out);
                }
                out.push_str(close);
            }
        }
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        Arc::make_mut(&mut self.nodes[id.0 as usize])
    }

    fn push(&mut self, kind: Kind) -> NodeId {
        self.nodes.push(Arc::new(Node { kind, parent: None, children: Vec::new() }));
        NodeId(self.nodes.len() as u32 - 1)
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    /// Empty for anything that is not an element.
    pub fn name(&self, id: NodeId) -> &str {
        match &self.node(id).kind {
            Kind::Element { name, .. } => name,
            _ => "",
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// Whether the node is still part of the document.
    pub fn attached(&self, id: NodeId) -> bool {
        let mut at = id;
        if id.0 as usize >= self.nodes.len() {
            return false;
        }
        while let Some(parent) = self.parent(at) {
            at = parent;
        }
        at == self.root
    }

    pub fn is_inside(&self, id: NodeId, ancestor: NodeId) -> bool {
        let mut at = Some(id);
        while let Some(node) = at {
            if node == ancestor {
                return true;
            }
            at = self.parent(node);
        }
        false
    }

    pub fn elements(&self, id: NodeId) -> impl DoubleEndedIterator<Item = NodeId> + '_ {
        self.node(id).children.iter().copied().filter(|c| matches!(self.node(*c).kind, Kind::Element { .. }))
    }

    pub fn child(&self, id: NodeId, name: &str) -> Option<NodeId> {
        self.elements(id).find(|c| self.name(*c) == name)
    }

    /// Unescaped character data directly inside the element, with `\n` line ends.
    pub fn text(&self, id: NodeId) -> String {
        let mut out = String::new();
        for child in &self.node(id).children {
            match &self.node(*child).kind {
                Kind::Text(raw) => out.push_str(&unescape(raw)),
                Kind::CData(raw) => out.push_str(&raw[9..raw.len() - 3]),
                _ => {}
            }
        }
        if out.contains('\r') { out.replace("\r\n", "\n") } else { out }
    }

    pub fn child_text(&self, id: NodeId, name: &str) -> Option<String> {
        self.child(id, name).map(|c| self.text(c))
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<String> {
        match &self.node(id).kind {
            Kind::Element { open, .. } => {
                attributes(open).find(|(n, _)| *n == name).map(|(_, v)| unescape(v).into_owned())
            }
            _ => None,
        }
    }

    /// Sets, or with `None` removes, an attribute. The others keep their text.
    pub fn has_attrs(&self, id: NodeId) -> bool {
        matches!(&self.node(id).kind, Kind::Element { open, .. } if attributes(open).next().is_some())
    }

    pub fn set_attr(&mut self, id: NodeId, name: &str, value: Option<&str>) {
        if self.attr(id, name).as_deref() == value {
            return;
        }
        let Kind::Element { name: tag, open, .. } = &mut self.node_mut(id).kind else { return };
        let end = if open.ends_with("/>") { "/>" } else { ">" };
        let mut new = format!("<{tag}");
        let mut done = false;
        for (n, raw) in attributes(open) {
            if n != name {
                // The value may hold a double quote when it was written in single ones.
                let quote = if raw.contains('"') { '\'' } else { '"' };
                new.push_str(&format!(" {n}={quote}{raw}{quote}"));
            } else if let (Some(value), false) = (value, done) {
                new.push_str(&format!(" {n}=\"{}\"", escape_attr(value)));
                done = true;
            }
        }
        if let (Some(value), false) = (value, done) {
            new.push_str(&format!(" {name}=\"{}\"", escape_attr(value)));
        }
        new.push_str(end);
        *open = new;
    }

    /// Replaces the element's whole content by text (`\n` line ends).
    pub fn set_text(&mut self, id: NodeId, text: &str) {
        if self.elements(id).next().is_none() && self.text(id) == text {
            return;
        }
        for child in std::mem::take(&mut self.node_mut(id).children) {
            self.node_mut(child).parent = None;
        }
        if text.is_empty() {
            self.make_empty(id);
            return;
        }
        let mut raw = escape_text(&text.replace("\r\n", "\n"));
        if self.newline != "\n" {
            raw = raw.replace('\n', self.newline);
        }
        let child = self.push(Kind::Text(raw));
        self.attach(id, 0, child);
    }

    /// A new element that is not in the document yet.
    pub fn create(&mut self, name: &str) -> NodeId {
        self.push(Kind::Element { name: name.into(), open: format!("<{name}/>"), close: String::new() })
    }

    /// Copies a subtree, for instance from another document.
    pub fn import(&mut self, from: &Document, id: NodeId) -> NodeId {
        let source = from.node(id);
        let copy = self.push(source.kind.clone());
        for child in &source.children {
            let child = self.import(from, *child);
            self.node_mut(child).parent = Some(copy);
            self.node_mut(copy).children.push(child);
        }
        copy
    }

    fn attach(&mut self, parent: NodeId, index: usize, child: NodeId) {
        if let Kind::Element { name, open, close } = &mut self.node_mut(parent).kind
            && close.is_empty()
        {
            let bare = open.trim_end_matches("/>").trim_end().to_string();
            *open = bare + ">";
            *close = format!("</{name}>");
        }
        self.node_mut(child).parent = Some(parent);
        self.node_mut(parent).children.insert(index, child);
    }

    fn make_empty(&mut self, id: NodeId) {
        if let Kind::Element { open, close, .. } = &mut self.node_mut(id).kind
            && !close.is_empty()
        {
            close.clear();
            open.pop();
            open.push_str("/>");
        }
    }

    fn depth(&self, id: NodeId) -> usize {
        std::iter::successors(self.parent(id), |p| self.parent(*p)).count()
    }

    fn line_break(&self, depth: usize) -> Kind {
        Kind::Text(format!("{}{}", self.newline, "  ".repeat(depth)))
    }

    fn is_blank(&self, id: NodeId) -> bool {
        matches!(&self.node(id).kind, Kind::Text(raw) if raw.trim().is_empty())
    }

    /// Inserts an element on its own line, before `before` or at the end.
    pub fn insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        debug_assert!(!self.is_inside(parent, child), "an element cannot go inside itself");
        let depth = self.depth(parent);
        let siblings = &self.node(parent).children;
        let elements = self.elements(parent).count();
        if elements == 0 {
            // Only white space, if anything, was in there.
            if siblings.iter().all(|c| self.is_blank(*c)) {
                self.node_mut(parent).children.clear();
            }
            let end = self.node(parent).children.len();
            let (first, last) = (self.line_break(depth + 1), self.line_break(depth));
            let (first, last) = (self.push(first), self.push(last));
            self.attach(parent, end, first);
            self.attach(parent, end + 1, child);
            self.attach(parent, end + 2, last);
        } else {
            let mut index = match before {
                Some(b) => siblings.iter().position(|c| *c == b).unwrap_or(siblings.len()),
                None => siblings.len(),
            };
            if index > 0 && self.is_blank(siblings[index - 1]) {
                index -= 1;
            }
            let space = self.line_break(depth + 1);
            let space = self.push(space);
            self.attach(parent, index, space);
            self.attach(parent, index + 1, child);
        }
        self.indent(child, depth + 1);
    }

    /// Takes an element out together with the white space before it.
    pub fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.parent(id) else { return };
        let Some(index) = self.node(parent).children.iter().position(|c| *c == id) else { return };
        let blank = index > 0 && self.is_blank(self.node(parent).children[index - 1]);
        let from = if blank { index - 1 } else { index };
        self.node_mut(parent).children.drain(from..=index);
        self.node_mut(id).parent = None;
        if self.node(parent).children.iter().all(|c| self.is_blank(*c)) {
            self.node_mut(parent).children.clear();
            self.make_empty(parent);
        }
    }

    /// Lines the element's inner tags up for a new depth. Text values stay as they are.
    fn indent(&mut self, id: NodeId, depth: usize) {
        if self.elements(id).next().is_none() {
            return;
        }
        let children = self.node(id).children.clone();
        for (i, child) in children.iter().enumerate() {
            if self.is_blank(*child) {
                let depth = if i + 1 == children.len() { depth } else { depth + 1 };
                self.node_mut(*child).kind = self.line_break(depth);
            } else {
                self.indent(*child, depth + 1);
            }
        }
    }
}

fn tag_len(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, b) in rest.bytes().enumerate() {
        match (quote, b) {
            (Some(q), _) if q == b => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(b),
            (None, b'>') => return Some(i + 1),
            _ => {}
        }
    }
    None
}

fn tag_name(open: &str) -> &str {
    let inner = &open[1..];
    &inner[..inner.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(inner.len())]
}

/// Names and raw (escaped) values.
fn attributes(open: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = &open[1 + tag_name(open).len()..];
    std::iter::from_fn(move || {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, tail) = after[1..].split_once(quote)?;
        rest = tail;
        Some((name.trim(), value))
    })
}

fn unescape(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].find(';').map(|end| (&rest[1..=end], end + 2));
        let decoded = entity.and_then(|(name, len)| {
            let c = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, len))
        });
        let (c, len) = decoded.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// XML 1.0 has no way to write these at all.
fn is_allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| is_allowed(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;").replace('\t', "&#9;").replace('\n', "&#10;").replace('\r', "&#13;")
}
