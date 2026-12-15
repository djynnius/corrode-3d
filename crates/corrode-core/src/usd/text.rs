//! Reading `.usda`, USD's text form.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::layer::{Layer, ListEdit, Prim, Reference, Specifier, Value, absolute};

/// Deeper nesting than any real file has.
const MAX_DEPTH: usize = 72;

pub fn parse(text: &str) -> Result<Layer, String> {
    let mut parser = Parser {
        text: text.as_bytes(),
        at: 0,
        depth: 0,
    };
    parser.layer().map_err(|problem| {
        let before = &parser.text[..parser.at.min(parser.text.len())];
        let line = 1 + before.iter().filter(|&&byte| byte == b'\n').count();
        format!("line {line}: {problem}")
    })
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    depth: usize,
}

/// How a list is changed: `prepend references = ...` and so on.
#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Whole,
    Front,
    Back,
    Remove,
    Reorder,
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

impl Parser<'_> {
    /// Step over spaces, line ends and comments.
    fn space(&mut self) {
        while let Some(&byte) = self.text.get(self.at) {
            if byte == b'#' {
                while self.text.get(self.at).is_some_and(|&byte| byte != b'\n') {
                    self.at += 1;
                }
            } else if byte.is_ascii_whitespace() || byte == b';' {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.space();
        self.text.get(self.at).copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.take(byte) {
            return Ok(());
        }
        let found = match self.text.get(self.at) {
            Some(&found) => format!("\"{}\"", char::from(found)),
            None => "the end of the file".into(),
        };
        Err(format!(
            "expected \"{}\" but found {found}",
            char::from(byte)
        ))
    }

    /// A name, with any `:` and `.` in it.
    fn word(&mut self) -> Result<String, String> {
        self.space();
        let start = self.at;
        while let Some(&byte) = self.text.get(self.at) {
            if !is_word(byte) && byte != b':' && byte != b'.' {
                break;
            }
            self.at += 1;
        }
        if start == self.at {
            return Err("expected a name".into());
        }
        Ok(String::from_utf8_lossy(&self.text[start..self.at]).into_owned())
    }

    /// Take the next name if it is this one.
    fn take_word(&mut self, wanted: &str) -> bool {
        let before = self.at;
        if self.word().is_ok_and(|word| word == wanted) {
            return true;
        }
        self.at = before;
        false
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = self.peek().filter(|byte| matches!(byte, b'"' | b'\''));
        let quote = quote.ok_or("expected text in quotes")?;
        let long = self.text[self.at..].starts_with(&[quote; 3]);
        self.at += if long { 3 } else { 1 };
        let mut bytes = Vec::new();
        loop {
            let rest = &self.text[self.at.min(self.text.len())..];
            let &byte = rest.first().ok_or("text in quotes that never ends")?;
            if byte == quote && (!long || rest.starts_with(&[quote; 3])) {
                self.at += if long { 3 } else { 1 };
                break;
            }
            self.at += 1;
            if byte != b'\\' {
                bytes.push(byte);
                continue;
            }
            let escaped = *rest.get(1).ok_or("text in quotes that never ends")?;
            self.at += 1;
            bytes.push(match escaped {
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                other => other,
            });
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A file's path, `@like this@`.
    fn asset(&mut self) -> Result<String, String> {
        self.expect(b'@')?;
        let long = self.text[self.at..].starts_with(b"@@");
        let mark: &[u8] = if long { b"@@@" } else { b"@" };
        self.at += if long { 2 } else { 0 };
        let rest = &self.text[self.at..];
        let length = rest
            .windows(mark.len())
            .position(|window| window == mark)
            .ok_or("a file path that never ends")?;
        self.at += length + mark.len();
        Ok(String::from_utf8_lossy(&rest[..length]).into_owned())
    }

    /// The path of a prim or property, `</Set/Table>`.
    fn path(&mut self, base: &str) -> Result<String, String> {
        self.expect(b'<')?;
        let rest = &self.text[self.at..];
        let length = rest.iter().position(|&byte| byte == b'>');
        let length = length.ok_or("a path that never ends")?;
        self.at += length + 1;
        let path = String::from_utf8_lossy(&rest[..length]).into_owned();
        Ok(if path.is_empty() {
            path
        } else {
            absolute(&path, base)
        })
    }

    fn number(&mut self) -> Result<Value, String> {
        self.space();
        let start = self.at;
        while let Some(&byte) = self.text.get(self.at) {
            if !byte.is_ascii_alphanumeric() && !matches!(byte, b'+' | b'-' | b'.') {
                break;
            }
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.text[start..self.at]).unwrap_or_default();
        if let Ok(whole) = word.parse::<i64>() {
            return Ok(Value::Int(whole));
        }
        word.parse()
            .map(Value::Float)
            .map_err(|_| format!("expected a value but found \"{word}\""))
    }

    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("values nested too deeply".into());
        }
        let value = match self.peek() {
            Some(b'"' | b'\'') => Value::Text(self.string()?.into()),
            Some(b'@') => Value::Asset(self.asset()?.into()),
            Some(b'<') => Value::Text(self.path("/")?.into()),
            Some(b'(') => self.list(b'(', b')')?,
            Some(b'[') => self.list(b'[', b']')?,
            Some(b'{') => Value::Dictionary(Arc::new(self.dictionary()?)),
            Some(byte) if byte.is_ascii_alphabetic() => {
                let word = self.word()?;
                match word.as_str() {
                    "None" => Value::None,
                    "true" | "True" => Value::Bool(true),
                    "false" | "False" => Value::Bool(false),
                    "inf" => Value::Float(f64::INFINITY),
                    "nan" => Value::Float(f64::NAN),
                    _ => Value::Text(word.into()),
                }
            }
            _ => self.number()?,
        };
        self.depth -= 1;
        Ok(value)
    }

    /// A vector or a list, run together into one list of plain values.
    fn list(&mut self, open: u8, close: u8) -> Result<Value, String> {
        self.expect(open)?;
        let mut ints: Vec<i64> = Vec::new();
        let mut floats: Vec<f64> = Vec::new();
        let mut texts: Vec<Arc<str>> = Vec::new();
        while !self.take(close) {
            match self.value()? {
                Value::Int(value) if floats.is_empty() => ints.push(value),
                Value::Int(value) => floats.push(value as f64),
                Value::Bool(value) => ints.push(i64::from(value)),
                Value::Ints(values) if floats.is_empty() => ints.extend(values.iter()),
                Value::Text(text) | Value::Asset(text) => texts.push(text),
                Value::Texts(values) => texts.extend(values.iter().cloned()),
                other => {
                    // One number with a point makes the whole list so.
                    floats.extend(ints.drain(..).map(|value| value as f64));
                    floats.extend(other.numbers().unwrap_or_default());
                }
            }
            if !self.take(b',') {
                self.expect(close)?;
                break;
            }
        }
        Ok(if !texts.is_empty() {
            Value::Texts(texts.into())
        } else if !floats.is_empty() {
            Value::Floats(floats.into())
        } else {
            Value::Ints(ints.into())
        })
    }

    fn dictionary(&mut self) -> Result<BTreeMap<String, Value>, String> {
        self.expect(b'{')?;
        let mut entries = BTreeMap::new();
        while !self.take(b'}') {
            self.word()?;
            if self.take(b'[') {
                self.expect(b']')?;
            }
            let key = match self.peek() {
                Some(b'"' | b'\'') => self.string()?,
                _ => self.word()?,
            };
            self.expect(b'=')?;
            entries.insert(key, self.value()?);
            self.take(b',');
        }
        Ok(entries)
    }

    fn edit(&mut self) -> Edit {
        for (word, edit) in [
            ("prepend", Edit::Front),
            ("append", Edit::Back),
            ("add", Edit::Back),
            ("delete", Edit::Remove),
            ("reorder", Edit::Reorder),
        ] {
            if self.take_word(word) {
                return edit;
            }
        }
        Edit::Whole
    }

    /// One item, or several in brackets, or `None` for none.
    fn items<T>(
        &mut self,
        mut one: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        if self.take_word("None") {
            return Ok(Vec::new());
        }
        if !self.take(b'[') {
            return Ok(vec![one(self)?]);
        }
        let mut items = Vec::new();
        while !self.take(b']') {
            items.push(one(self)?);
            if !self.take(b',') {
                self.expect(b']')?;
                break;
            }
        }
        Ok(items)
    }

    fn reference(&mut self, base: &str) -> Result<Reference, String> {
        let mut reference = Reference::default();
        if self.peek() == Some(b'@') {
            reference.file = self.asset()?;
        }
        if self.peek() == Some(b'<') {
            reference.prim = self.path(base)?;
        }
        if self.peek() == Some(b'(') {
            self.skip_group()?;
        }
        Ok(reference)
    }

    /// Step over a bracketed group and all that is in it.
    fn skip_group(&mut self) -> Result<(), String> {
        let mut depth = 0_usize;
        loop {
            match self.peek().ok_or("a bracket that never closes")? {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        self.at += 1;
                        return Ok(());
                    }
                }
                b'"' | b'\'' => {
                    self.string()?;
                    continue;
                }
                b'@' => {
                    self.asset()?;
                    continue;
                }
                _ => {}
            }
            self.at += 1;
        }
    }

    fn layer(&mut self) -> Result<Layer, String> {
        if !self.text.starts_with(b"#usda") {
            return Err("a .usda file begins with \"#usda 1.0\"".into());
        }
        let mut layer = Layer::default();
        layer.root.specifier = Specifier::Def;
        if self.peek() == Some(b'(') {
            self.prim_metadata(&mut layer.root, "/", Some(&mut layer.sublayers))?;
        }
        while self.peek().is_some() {
            self.item(&mut layer.root, "/")?;
        }
        Ok(layer)
    }

    /// The part in round brackets after a prim's name, or at the top of a
    /// file, where it may name sublayers.
    fn prim_metadata(
        &mut self,
        prim: &mut Prim,
        path: &str,
        mut sublayers: Option<&mut Vec<String>>,
    ) -> Result<(), String> {
        self.expect(b'(')?;
        while !self.take(b')') {
            if matches!(self.peek(), Some(b'"' | b'\'')) {
                self.string()?;
                continue;
            }
            let edit = self.edit();
            let key = self.word()?;
            self.expect(b'=')?;
            match key.as_str() {
                "references" => {
                    let items = self.items(|parser| parser.reference(path))?;
                    apply(&mut prim.references, edit, items);
                }
                "payload" => {
                    let items = self.items(|parser| parser.reference(path))?;
                    apply(&mut prim.payloads, edit, items);
                }
                "inherits" => {
                    let items = self.items(|parser| parser.reference(path))?;
                    apply(&mut prim.inherits, edit, items);
                }
                "specializes" => {
                    let items = self.items(|parser| parser.reference(path))?;
                    apply(&mut prim.specializes, edit, items);
                }
                "variants" => {
                    for (set, choice) in self.dictionary()? {
                        prim.selections
                            .insert(set, choice.text().unwrap_or_default().into());
                    }
                }
                "subLayers" if sublayers.is_some() => {
                    let files = self.items(|parser| parser.reference("/"))?;
                    if let Some(sublayers) = sublayers.as_deref_mut() {
                        sublayers.extend(files.into_iter().map(|reference| reference.file));
                    }
                }
                // Moments and other odd forms that nothing here needs.
                "relocates" | "clips" => self.skip_group()?,
                _ => {
                    let value = self.value()?;
                    if edit == Edit::Whole {
                        prim.metadata.insert(key, value);
                    }
                }
            }
            self.take(b',');
        }
        Ok(())
    }

    /// A prim, a property or a set of variants.
    fn item(&mut self, parent: &mut Prim, path: &str) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("things nested too deeply".into());
        }
        let start = self.at;
        let specifier = match self.word()?.as_str() {
            "def" => Some(Specifier::Def),
            "over" => Some(Specifier::Over),
            "class" => Some(Specifier::Class),
            _ => None,
        };
        if let Some(specifier) = specifier {
            let kind = match self.peek() {
                Some(b'"' | b'\'') => String::new(),
                _ => self.word()?,
            };
            let name = self.string()?;
            let path = absolute(&name, path);
            let prim = parent.child_mut(&name);
            prim.specifier = specifier;
            prim.kind = kind;
            if self.peek() == Some(b'(') {
                self.prim_metadata(prim, &path, None)?;
            }
            self.body(prim, &path)?;
        } else {
            self.at = start;
            if self.take_word("variantSet") {
                self.variant_set(parent, path)?;
            } else {
                self.property(parent, path)?;
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn body(&mut self, prim: &mut Prim, path: &str) -> Result<(), String> {
        self.expect(b'{')?;
        while !self.take(b'}') {
            self.item(prim, path)?;
        }
        Ok(())
    }

    fn variant_set(&mut self, prim: &mut Prim, path: &str) -> Result<(), String> {
        let set = self.string()?;
        self.expect(b'=')?;
        self.expect(b'{')?;
        while !self.take(b'}') {
            let name = self.string()?;
            let mut variant = Prim::default();
            if self.peek() == Some(b'(') {
                self.prim_metadata(&mut variant, path, None)?;
            }
            self.body(&mut variant, path)?;
            prim.variants
                .entry(set.clone())
                .or_default()
                .insert(name, variant);
        }
        Ok(())
    }

    fn property(&mut self, prim: &mut Prim, path: &str) -> Result<(), String> {
        let edit = self.edit();
        // `reorder nameChildren = [...]` and the like say only the order.
        if edit == Edit::Reorder {
            self.word()?;
            if self.peek() != Some(b'=') {
                self.word()?;
            }
            self.expect(b'=')?;
            return self.skip_group();
        }
        while self.take_word("custom") || self.take_word("uniform") || self.take_word("varying") {}
        let relationship = self.take_word("rel");
        if !relationship {
            self.word()?;
            if self.take(b'[') {
                self.expect(b']')?;
            }
        }
        let written = self.word()?;
        let (name, part) = match written.rsplit_once('.') {
            Some((name, part)) => (name.to_owned(), part),
            None => (written.clone(), ""),
        };
        let property = prim.properties.entry(name).or_default();
        if self.take(b'=') {
            if relationship || part == "connect" {
                let targets = self.items(|parser| parser.path(path))?;
                apply(&mut property.targets, edit, targets);
            } else if part == "timeSamples" {
                self.expect(b'{')?;
                while !self.take(b'}') {
                    let time = self.number()?.number().unwrap_or_default();
                    self.expect(b':')?;
                    property.samples.push((time, self.value()?));
                    self.take(b',');
                }
                property.samples.sort_by(|a, b| a.0.total_cmp(&b.0));
            } else if part.is_empty() {
                property.value = Some(self.value()?);
            } else {
                // A spline: its knots are not read.
                self.skip_group()?;
            }
        }
        if self.take(b'(') {
            while !self.take(b')') {
                if matches!(self.peek(), Some(b'"' | b'\'')) {
                    self.string()?;
                    continue;
                }
                self.edit();
                let key = self.word()?;
                self.expect(b'=')?;
                let value = self.value()?;
                property.metadata.insert(key, value);
                self.take(b',');
            }
        }
        Ok(())
    }
}

fn apply<T>(list: &mut ListEdit<T>, edit: Edit, items: Vec<T>) {
    match edit {
        Edit::Whole => list.explicit = Some(items),
        Edit::Front => list.front = items,
        Edit::Back => list.back.extend(items),
        Edit::Remove => list.removed = items,
        Edit::Reorder => {}
    }
}
