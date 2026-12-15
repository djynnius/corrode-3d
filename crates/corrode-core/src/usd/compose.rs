//! Putting USD files together: each file may be laid over others, and each
//! thing in it may bring in things from elsewhere.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::archive::Archive;
use super::layer::{Layer, ListEdit, Prim, Reference, Specifier, Value};
use super::{binary, text};

/// More things than a scene that could be shown would have. Stops files
/// that bring in themselves.
const MAX_PRIMS: usize = 4_000_000;
/// How long a chain of things bringing in things may be.
const MAX_CHAIN: usize = 24;
const MAX_TREE_DEPTH: usize = 64;

/// Hands over a file by its path relative to the first one's folder.
pub type Open<'a> = dyn FnMut(&str) -> Result<Vec<u8>, String> + 'a;

pub struct Composer<'a> {
    open: &'a mut Open<'a>,
    archives: BTreeMap<String, Archive>,
    /// Files already read, with the files they are laid over.
    stacks: BTreeMap<String, Result<Rc<Prim>, String>>,
    pub warnings: BTreeSet<String>,
    prims: usize,
}

impl<'a> Composer<'a> {
    pub fn new(open: &'a mut Open<'a>) -> Self {
        Self {
            open,
            archives: BTreeMap::new(),
            stacks: BTreeMap::new(),
            warnings: BTreeSet::new(),
            prims: 0,
        }
    }

    /// The whole scene that starts from a file.
    pub fn scene(&mut self, name: &str, bytes: &[u8]) -> Result<Prim, String> {
        let layer = self.parse(name, bytes)?;
        let root = self.stack(name, layer, &mut vec![name.to_owned()])?;
        self.stacks
            .insert(name.to_owned(), Ok(Rc::new(root.clone())));
        self.tree(root, "", 0)
    }

    /// The bytes of a file, which may be inside an archive:
    /// `props.usdz[textures/wood.png]`.
    pub fn file(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let Some((archive, inner)) = split_archive(name) else {
            return (self.open)(name);
        };
        if !self.archives.contains_key(archive) {
            let bytes = (self.open)(archive)?;
            let read = Archive::read(&bytes)?;
            self.archives.insert(archive.to_owned(), read);
        }
        let file = self.archives[archive].file(inner);
        file.map(<[u8]>::to_vec)
            .ok_or_else(|| format!("{archive} holds no {inner}"))
    }

    fn parse(&mut self, name: &str, bytes: &[u8]) -> Result<Layer, String> {
        if bytes.starts_with(b"PK") {
            let archive = Archive::read(bytes)?;
            let first = archive.first.clone();
            let inner = archive.file(&first).unwrap_or_default().to_vec();
            self.archives.insert(name.to_owned(), archive);
            if inner.starts_with(b"PK") {
                return Err("the .usdz file holds another .usdz where its scene should be".into());
            }
            return self.parse(&format!("{name}[{first}]"), &inner);
        }
        let mut layer = if bytes.starts_with(b"PXR-USDC") {
            binary::parse(bytes)?
        } else {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| "this is neither a text nor a binary USD file".to_owned())?;
            text::parse(text)?
        };
        // From here on every path to a file is in full.
        for file in &mut layer.sublayers {
            *file = resolve(file, name);
        }
        locate_files(&mut layer.root, name);
        Ok(layer)
    }

    /// Lay a file over those beneath it.
    fn stack(&mut self, name: &str, layer: Layer, above: &mut Vec<String>) -> Result<Prim, String> {
        let mut root = layer.root;
        for file in layer.sublayers {
            if above.contains(&file) {
                return Err(format!("{file} is laid over itself"));
            }
            let read = self.file(&file).and_then(|bytes| self.parse(&file, &bytes));
            match read {
                Ok(weaker) => {
                    above.push(file.clone());
                    let weaker = self.stack(&file, weaker, above)?;
                    above.pop();
                    merge(&mut root, weaker, true);
                }
                Err(error) => {
                    let warning = format!("the layer {file} could not be read: {error}");
                    self.warnings.insert(warning);
                }
            }
        }
        // References that name no file mean this one, with all its layers.
        if above.len() == 1 {
            settle(&mut root, name);
        }
        Ok(root)
    }

    /// The file a reference names, read once however often it is used.
    fn referenced(&mut self, name: &str) -> Result<Rc<Prim>, String> {
        if let Some(read) = self.stacks.get(name) {
            return read.clone();
        }
        let read = self
            .file(name)
            .and_then(|bytes| self.parse(name, &bytes))
            .and_then(|layer| self.stack(name, layer, &mut vec![name.to_owned()]))
            .map(Rc::new);
        self.stacks.insert(name.to_owned(), read.clone());
        read
    }

    /// Bring in everything a prim and those under it point to.
    fn tree(&mut self, prim: Prim, path: &str, depth: usize) -> Result<Prim, String> {
        if depth > MAX_TREE_DEPTH {
            return Err("things are nested too deeply, or bring in themselves".into());
        }
        let mut prim = self.expand(prim, path, &BTreeMap::new(), 0)?;
        let children = std::mem::take(&mut prim.children);
        for (name, child) in children {
            let active = child.metadata.get("active").and_then(Value::truth);
            if active == Some(false) {
                continue;
            }
            let child = self.tree(child, &format!("{path}/{name}"), depth + 1)?;
            prim.children.insert(name, child);
        }
        Ok(prim)
    }

    /// Bring in what one prim points to. What it says itself is strongest,
    /// then what it inherits, its variants, its references and payloads,
    /// and last what it specializes.
    fn expand(
        &mut self,
        mut prim: Prim,
        path: &str,
        chosen: &BTreeMap<String, String>,
        chain: usize,
    ) -> Result<Prim, String> {
        if chain > MAX_CHAIN {
            return Err(format!("{path} brings in itself"));
        }
        self.prims += 1;
        if self.prims > MAX_PRIMS {
            return Err("the scene holds too many things, or brings in itself".into());
        }
        // A choice of variant made by whatever brought this in wins.
        let mut choices = chosen.clone();
        for (set, choice) in &prim.selections {
            choices.entry(set.clone()).or_insert_with(|| choice.clone());
        }

        let mut variants = std::mem::take(&mut prim.variants);
        let inherits = std::mem::take(&mut prim.inherits).items();
        let mut weaker = std::mem::take(&mut prim.references).items();
        weaker.extend(std::mem::take(&mut prim.payloads).items());
        weaker.extend(std::mem::take(&mut prim.specializes).items());

        for reference in inherits {
            self.bring(&mut prim, &reference, path, &choices, chain)?;
        }
        // One variant may choose another set's, so go on until none is left
        // with a choice.
        while let Some((set, name)) = variants
            .keys()
            .find_map(|set| Some((set.clone(), choices.get(set)?.clone())))
        {
            let mut options = variants.remove(&set).unwrap_or_default();
            if let Some(variant) = options.remove(&name) {
                let variant = self.expand(variant, path, &choices, chain + 1)?;
                for (set, choice) in &variant.selections {
                    choices.entry(set.clone()).or_insert_with(|| choice.clone());
                }
                merge(&mut prim, variant, false);
            }
        }
        for reference in weaker {
            self.bring(&mut prim, &reference, path, &choices, chain)?;
        }
        Ok(prim)
    }

    fn bring(
        &mut self,
        prim: &mut Prim,
        reference: &Reference,
        path: &str,
        choices: &BTreeMap<String, String>,
        chain: usize,
    ) -> Result<(), String> {
        let root = match self.referenced(&reference.file) {
            Ok(root) => root,
            Err(error) => {
                let warning = format!("{} could not be read: {error}", reference.file);
                self.warnings.insert(warning);
                return Ok(());
            }
        };
        let from = if reference.prim.is_empty() {
            let default = root.metadata.get("defaultPrim").and_then(Value::text);
            default.map(|name| format!("/{}", name.trim_start_matches('/')))
        } else {
            Some(reference.prim.clone())
        };
        let Some((from, found)) = from.and_then(|from| root.at(&from).map(|prim| (from, prim)))
        else {
            let what = if reference.prim.is_empty() {
                "a default prim"
            } else {
                &reference.prim
            };
            self.warnings
                .insert(format!("{} has no {what} to bring in", reference.file));
            return Ok(());
        };
        self.prims += count(found, MAX_PRIMS);
        if self.prims > MAX_PRIMS {
            return Err("the scene holds too many things, or brings in itself".into());
        }
        let mut weaker = found.clone();
        // The pattern's own name for what it is does not carry over.
        if weaker.specifier == Specifier::Class {
            weaker.specifier = prim.specifier;
        }
        rename(&mut weaker, &from, path);
        let weaker = self.expand(weaker, path, choices, chain + 1)?;
        merge(prim, weaker, false);
        Ok(())
    }
}

fn count(prim: &Prim, limit: usize) -> usize {
    let mut total = 1;
    for child in prim.children.values() {
        if total > limit {
            break;
        }
        total += count(child, limit);
    }
    total
}

/// `props.usdz[textures/wood.png]` as its two halves.
fn split_archive(name: &str) -> Option<(&str, &str)> {
    let (archive, inner) = name.strip_suffix(']')?.split_once('[')?;
    archive
        .to_ascii_lowercase()
        .ends_with(".usdz")
        .then_some((archive, inner))
}

/// The full path of a file named in another.
fn resolve(file: &str, named_in: &str) -> String {
    if file.is_empty() || file.starts_with('/') || file.contains("://") {
        return file.into();
    }
    if let Some((archive, inner)) = split_archive(named_in) {
        return format!("{archive}[{}]", join(inner, file));
    }
    join(named_in, file)
}

/// `file` as seen from the folder `beside` is in.
fn join(beside: &str, file: &str) -> String {
    let file = file.replace('\\', "/");
    let is_absolute = beside.starts_with('/');
    let mut parts: Vec<&str> = beside.split('/').filter(|part| !part.is_empty()).collect();
    parts.pop();
    for part in file.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|&last| last != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    format!("{}{}", if is_absolute { "/" } else { "" }, parts.join("/"))
}

/// Call `change` on a prim and everything under it, variants included.
fn visit(prim: &mut Prim, change: &mut dyn FnMut(&mut Prim)) {
    change(prim);
    let variants = prim.variants.values_mut().flat_map(BTreeMap::values_mut);
    for child in prim.children.values_mut().chain(variants) {
        visit(child, change);
    }
}

fn locate_files(root: &mut Prim, name: &str) {
    visit(root, &mut |prim| {
        for list in [&mut prim.references, &mut prim.payloads] {
            list.for_each(|reference| reference.file = resolve(&reference.file, name));
        }
        for property in prim.properties.values_mut() {
            let samples = property.samples.iter_mut().map(|(_, value)| value);
            for value in property.value.iter_mut().chain(samples) {
                if let Value::Asset(file) = value {
                    *file = resolve(file, name).into();
                }
            }
            // A path through a variant means the thing itself.
            property.targets.for_each(|target| {
                while let Some((start, end)) = target.find('{').zip(target.find('}')) {
                    if end < start {
                        break;
                    }
                    let after = &target[end + 1..];
                    let gap = if after.is_empty() || after.starts_with(['/', '.', '{']) {
                        ""
                    } else {
                        "/"
                    };
                    *target = format!("{}{gap}{after}", &target[..start]);
                }
            });
        }
    });
}

/// Once a file's layers are together, its lists are whole.
fn settle(root: &mut Prim, name: &str) {
    visit(root, &mut |prim| {
        for list in [
            &mut prim.references,
            &mut prim.payloads,
            &mut prim.inherits,
            &mut prim.specializes,
        ] {
            let mut items = list.items();
            for reference in &mut items {
                if reference.file.is_empty() {
                    reference.file = name.into();
                }
            }
            *list = ListEdit {
                explicit: Some(items),
                ..ListEdit::default()
            };
        }
    });
}

/// Point paths inside `from` at the same things under `to`.
fn rename(prim: &mut Prim, from: &str, to: &str) {
    visit(prim, &mut |prim| {
        for property in prim.properties.values_mut() {
            property.targets.for_each(|target| {
                if let Some(rest) = target.strip_prefix(from)
                    && (rest.is_empty() || rest.starts_with(['/', '.']))
                {
                    *target = format!("{to}{rest}");
                }
            });
        }
    });
}

/// Add to a prim what a weaker account of it says. Within one file's
/// layers lists are edited; between files they are put one after another.
fn merge(strong: &mut Prim, weak: Prim, same_file: bool) {
    if strong.specifier == Specifier::Over {
        strong.specifier = weak.specifier;
    }
    if strong.kind.is_empty() {
        strong.kind = weak.kind;
    }
    for (name, value) in weak.metadata {
        strong.metadata.entry(name).or_insert(value);
    }
    for (set, choice) in weak.selections {
        strong.selections.entry(set).or_insert(choice);
    }
    for (list, weaker) in [
        (&mut strong.references, weak.references),
        (&mut strong.payloads, weak.payloads),
        (&mut strong.inherits, weak.inherits),
        (&mut strong.specializes, weak.specializes),
    ] {
        if same_file {
            list.over(&weaker);
        } else if !weaker.is_empty() {
            let mut items = list.items();
            items.extend(weaker.items());
            list.explicit = Some(items);
        }
    }
    for (name, weaker) in weak.properties {
        let property = strong.properties.entry(name).or_default();
        if property.value.is_none() && property.samples.is_empty() {
            property.value = weaker.value;
            property.samples = weaker.samples;
        }
        property.targets.over(&weaker.targets);
        for (key, value) in weaker.metadata {
            property.metadata.entry(key).or_insert(value);
        }
    }
    for (set, options) in weak.variants {
        let set = strong.variants.entry(set).or_default();
        for (name, variant) in options {
            merge(set.entry(name).or_default(), variant, same_file);
        }
    }
    for (name, child) in weak.children {
        match strong.children.get_mut(&name) {
            Some(stronger) => merge(stronger, child, same_file),
            None => {
                let place = strong.children.len();
                strong.children.insert(name, Prim { place, ..child });
            }
        }
    }
}
