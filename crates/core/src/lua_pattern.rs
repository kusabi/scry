//! Lua's own text patterns (`%a+`, `(.-)`), as in Lua 5.3, but they can be stopped.
//!
//! Lua's are written in C. A pattern made for it keeps those busy for years, and nothing can end that: neither a
//! limit on instructions nor the user. In this crate because it is the one that is always optimised.

pub enum Capture {
    Text(usize, usize),
    /// Of `()`, from 0.
    Position(usize),
}

pub struct Match {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<Capture>,
}

/// How deep repeats and captures may lie in each other, as in Lua.
const DEPTH: usize = 200;
const CAPTURES: usize = 32;

#[derive(Clone, Copy, PartialEq)]
enum Length {
    Open,
    Position,
    Known(usize),
}

struct Matcher<'a> {
    text: &'a [u8],
    pattern: &'a [u8],
    captures: Vec<(usize, Length)>,
    depth: usize,
    steps: u32,
    go_on: &'a dyn Fn() -> Result<(), String>,
}

/// The first place from `from` on where the pattern fits, or only `from` itself. One that ends at `last` does not
/// count. A `^` is nothing special here. `go_on` is asked now and then.
pub fn find(
    text: &[u8],
    pattern: &[u8],
    from: usize,
    last: Option<usize>,
    only_here: bool,
    go_on: &dyn Fn() -> Result<(), String>,
) -> Result<Option<Match>, String> {
    let mut m = Matcher { text, pattern, captures: Vec::new(), depth: 0, steps: 0, go_on };
    for start in from..=text.len() {
        m.captures.clear();
        if let Some(end) = m.fits(start, 0)?
            && Some(end) != last
        {
            let captures = m.captures.iter().map(|&(at, length)| match length {
                Length::Known(len) => Ok(Capture::Text(at, at + len)),
                Length::Position => Ok(Capture::Position(at)),
                Length::Open => Err("unfinished capture".to_string()),
            });
            return Ok(Some(Match { start, end, captures: captures.collect::<Result<_, _>>()? }));
        }
        if only_here {
            break;
        }
    }
    Ok(None)
}

impl Matcher<'_> {
    fn step(&mut self) -> Result<(), String> {
        self.steps = self.steps.wrapping_add(1);
        if self.steps.is_multiple_of(4096) { (self.go_on)() } else { Ok(()) }
    }

    /// Where what fits ends.
    fn fits(&mut self, s: usize, p: usize) -> Result<Option<usize>, String> {
        if self.depth == DEPTH {
            return Err("pattern too complex".into());
        }
        self.depth += 1;
        let end = self.fits_here(s, p);
        self.depth -= 1;
        end
    }

    fn fits_here(&mut self, mut s: usize, mut p: usize) -> Result<Option<usize>, String> {
        let pattern = self.pattern;
        loop {
            self.step()?;
            let Some(&c) = pattern.get(p) else { return Ok(Some(s)) };
            let next = pattern.get(p + 1).copied();
            match (c, next) {
                (b'(', Some(b')')) => return self.open(s, p + 2, Length::Position),
                (b'(', _) => return self.open(s, p + 1, Length::Open),
                (b')', _) => return self.close(s, p + 1),
                (b'$', None) => return Ok((s == self.text.len()).then_some(s)),
                (b'%', Some(b'b')) => {
                    let Some(end) = self.balance(s, p + 2)? else { return Ok(None) };
                    s = end;
                    p += 4;
                    continue;
                }
                (b'%', Some(b'f')) => {
                    p += 2;
                    if pattern.get(p) != Some(&b'[') {
                        return Err("missing '[' after '%f' in pattern".into());
                    }
                    let end = self.class_end(p)?;
                    let set = &pattern[p..end];
                    let before = if s == 0 { 0 } else { self.text[s - 1] };
                    let here = self.text.get(s).copied().unwrap_or(0);
                    if in_set(before, set) || !in_set(here, set) {
                        return Ok(None);
                    }
                    p = end;
                    continue;
                }
                (b'%', Some(digit @ b'0'..=b'9')) => {
                    let known = (digit as usize).checked_sub(b'1' as usize).and_then(|i| self.captures.get(i));
                    let known = known.filter(|c| c.1 != Length::Open);
                    let &(at, length) = known.ok_or_else(|| format!("invalid capture index %{}", digit as char))?;
                    let Length::Known(len) = length else { return Ok(None) };
                    if self.text.get(s..s + len) != Some(&self.text[at..at + len]) {
                        return Ok(None);
                    }
                    s += len;
                    p += 2;
                    continue;
                }
                _ => {}
            }
            let end = self.class_end(p)?;
            let repeat = pattern.get(end).copied();
            let is_one = self.is_one(s, p, end);
            match repeat {
                Some(b'?') => {
                    if is_one && let Some(end) = self.fits(s + 1, end + 1)? {
                        return Ok(Some(end));
                    }
                    p = end + 1;
                }
                Some(b'+') if !is_one => return Ok(None),
                Some(b'+') => return self.most(s + 1, s + 1, p, end),
                Some(b'*') => return self.most(s, s, p, end),
                Some(b'-') => return self.least(s, p, end),
                _ if !is_one => return Ok(None),
                _ => {
                    s += 1;
                    p = end;
                }
            }
        }
    }

    fn most(&mut self, least: usize, mut s: usize, p: usize, end: usize) -> Result<Option<usize>, String> {
        while self.is_one(s, p, end) {
            self.step()?;
            s += 1;
        }
        loop {
            if let Some(end) = self.fits(s, end + 1)? {
                return Ok(Some(end));
            }
            if s == least {
                return Ok(None);
            }
            s -= 1;
        }
    }

    fn least(&mut self, mut s: usize, p: usize, end: usize) -> Result<Option<usize>, String> {
        loop {
            if let Some(end) = self.fits(s, end + 1)? {
                return Ok(Some(end));
            }
            if !self.is_one(s, p, end) {
                return Ok(None);
            }
            s += 1;
        }
    }

    fn open(&mut self, s: usize, p: usize, length: Length) -> Result<Option<usize>, String> {
        if self.captures.len() == CAPTURES {
            return Err("too many captures".into());
        }
        let level = self.captures.len();
        self.captures.push((s, length));
        let end = self.fits(s, p)?;
        if end.is_none() {
            self.captures.truncate(level);
        }
        Ok(end)
    }

    fn close(&mut self, s: usize, p: usize) -> Result<Option<usize>, String> {
        let open = self.captures.iter().rposition(|c| c.1 == Length::Open).ok_or("invalid pattern capture")?;
        self.captures[open].1 = Length::Known(s - self.captures[open].0);
        let end = self.fits(s, p)?;
        if end.is_none() {
            self.captures[open].1 = Length::Open;
        }
        Ok(end)
    }

    /// `%bxy`: up to the `y` that belongs to the `x` here.
    fn balance(&mut self, s: usize, p: usize) -> Result<Option<usize>, String> {
        let Some(&[open, close]) = self.pattern.get(p..p + 2) else {
            return Err("malformed pattern (missing arguments to '%b')".into());
        };
        if self.text.get(s) != Some(&open) {
            return Ok(None);
        }
        let mut depth = 1;
        for at in s + 1..self.text.len() {
            self.step()?;
            let c = self.text[at];
            if c == close {
                depth -= 1;
                if depth == 0 {
                    return Ok(Some(at + 1));
                }
            } else if c == open {
                depth += 1;
            }
        }
        Ok(None)
    }

    /// Where the letter, class or set at `p` ends.
    fn class_end(&self, mut p: usize) -> Result<usize, String> {
        let pattern = self.pattern;
        let c = pattern[p];
        p += 1;
        if c == b'%' {
            return if p < pattern.len() { Ok(p + 1) } else { Err("malformed pattern (ends with '%')".into()) };
        }
        if c != b'[' {
            return Ok(p);
        }
        if pattern.get(p) == Some(&b'^') {
            p += 1;
        }
        // A `]` that comes first belongs to the set.
        loop {
            let c = *pattern.get(p).ok_or("malformed pattern (missing ']')")?;
            p += 1;
            if c == b'%' && p < pattern.len() {
                p += 1;
            }
            if pattern.get(p) == Some(&b']') {
                return Ok(p + 1);
            }
        }
    }

    fn is_one(&self, s: usize, p: usize, end: usize) -> bool {
        let Some(&c) = self.text.get(s) else { return false };
        match self.pattern[p] {
            b'.' => true,
            b'%' => in_class(c, self.pattern[p + 1]),
            b'[' => in_set(c, &self.pattern[p..end]),
            own => own == c,
        }
    }
}

/// `set` with its brackets.
fn in_set(c: u8, set: &[u8]) -> bool {
    let end = set.len() - 1;
    let is_not = set[1] == b'^';
    let mut p = if is_not { 2 } else { 1 };
    while p < end {
        if set[p] == b'%' {
            p += 1;
            if in_class(c, set[p]) {
                return !is_not;
            }
        } else if set[p + 1] == b'-' && p + 2 < end {
            if (set[p]..=set[p + 2]).contains(&c) {
                return !is_not;
            }
            p += 2;
        } else if set[p] == c {
            return !is_not;
        }
        p += 1;
    }
    is_not
}

fn in_class(c: u8, class: u8) -> bool {
    let is = match class.to_ascii_lowercase() {
        b'a' => c.is_ascii_alphabetic(),
        b'c' => c.is_ascii_control(),
        b'd' => c.is_ascii_digit(),
        b'g' => c.is_ascii_graphic(),
        b'l' => c.is_ascii_lowercase(),
        b'p' => c.is_ascii_punctuation(),
        b's' => c.is_ascii_whitespace() || c == 0x0b,
        b'u' => c.is_ascii_uppercase(),
        b'w' => c.is_ascii_alphanumeric(),
        b'x' => c.is_ascii_hexdigit(),
        b'z' => c == 0,
        _ => return class == c,
    };
    is != class.is_ascii_uppercase()
}

/// Where a text stands in another one, in a time that both together set: Lua's own multiplies them.
pub fn find_plain(text: &[u8], what: &[u8]) -> Option<usize> {
    memchr::memmem::find(text, what)
}
