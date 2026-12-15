//! What one USD file says, before files are combined.

use std::collections::BTreeMap;
use std::sync::Arc;

/// A value of a property or a piece of metadata.
///
/// USD has dozens of types. Those that differ only in precision are held
/// alike: every whole number as [`Value::Int`], every vector, quaternion
/// and matrix, and every list of numbers, as a run of numbers.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Nothing, or a value taken away on purpose.
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// A string or a token.
    Text(Arc<str>),
    /// The path of another file.
    Asset(Arc<str>),
    /// Numbers side by side: one vector, or a list of numbers or vectors.
    Floats(Arc<[f64]>),
    Ints(Arc<[i64]>),
    Texts(Arc<[Arc<str>]>),
    Dictionary(Arc<BTreeMap<String, Value>>),
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(*value as f64),
            Self::Float(value) => Some(*value),
            Self::Bool(value) => Some(f64::from(u8::from(*value))),
            Self::Floats(values) if values.len() == 1 => Some(values[0]),
            Self::Ints(values) if values.len() == 1 => Some(values[0] as f64),
            _ => None,
        }
    }

    pub fn truth(&self) -> Option<bool> {
        self.number().map(|value| value != 0.0)
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) | Self::Asset(text) => Some(text),
            _ => None,
        }
    }

    /// Every number in the value, in order.
    pub fn numbers(&self) -> Option<Vec<f64>> {
        match self {
            Self::Floats(values) => Some(values.to_vec()),
            Self::Ints(values) => Some(values.iter().map(|&value| value as f64).collect()),
            _ => self.number().map(|value| vec![value]),
        }
    }

    pub fn ints(&self) -> Option<Vec<i64>> {
        match self {
            Self::Ints(values) => Some(values.to_vec()),
            Self::Int(value) => Some(vec![*value]),
            // An empty list does not say what it is a list of.
            Self::Floats(values) if values.is_empty() => Some(Vec::new()),
            _ => None,
        }
    }

    pub fn texts(&self) -> Option<&[Arc<str>]> {
        match self {
            Self::Texts(values) => Some(values),
            _ => None,
        }
    }

    /// The first `N` numbers, for a vector.
    pub fn vector<const N: usize>(&self) -> Option<[f64; N]> {
        self.numbers()?.get(..N)?.try_into().ok()
    }
}

/// An edit to a list that weaker files may also add to.
#[derive(Clone, Debug, PartialEq)]
pub struct ListEdit<T> {
    /// The whole list, replacing what weaker files say.
    pub explicit: Option<Vec<T>>,
    pub front: Vec<T>,
    pub back: Vec<T>,
    pub removed: Vec<T>,
}

impl<T> Default for ListEdit<T> {
    fn default() -> Self {
        Self {
            explicit: None,
            front: Vec::new(),
            back: Vec::new(),
            removed: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> ListEdit<T> {
    pub fn is_empty(&self) -> bool {
        self.explicit.is_none()
            && self.front.is_empty()
            && self.back.is_empty()
            && self.removed.is_empty()
    }

    /// The list this makes on its own.
    pub fn items(&self) -> Vec<T> {
        match &self.explicit {
            Some(items) => items.clone(),
            None => self.front.iter().chain(&self.back).cloned().collect(),
        }
    }

    /// Lay this edit over a weaker one.
    pub fn over(&mut self, weaker: &Self) {
        if self.explicit.is_some() {
            return;
        }
        let keep = |item: &&T| {
            !self.front.contains(item) && !self.back.contains(item) && !self.removed.contains(item)
        };
        if let Some(items) = &weaker.explicit {
            let kept = items.iter().filter(keep).cloned();
            let whole = self.front.iter().cloned().chain(kept);
            self.explicit = Some(whole.chain(self.back.iter().cloned()).collect());
            return;
        }
        let front: Vec<T> = weaker.front.iter().filter(keep).cloned().collect();
        let back: Vec<T> = weaker.back.iter().filter(keep).cloned().collect();
        let removed = weaker
            .removed
            .iter()
            .filter(keep)
            .cloned()
            .collect::<Vec<_>>();
        self.front.extend(front);
        self.back.splice(0..0, back);
        self.removed.extend(removed);
    }

    pub fn for_each(&mut self, mut change: impl FnMut(&mut T)) {
        let lists = [&mut self.front, &mut self.back, &mut self.removed];
        for item in self
            .explicit
            .iter_mut()
            .flatten()
            .chain(lists.into_iter().flatten())
        {
            change(item);
        }
    }
}

/// A pointer to a thing in this or another file, to be brought in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reference {
    /// The other file, or empty for this one.
    pub file: String,
    /// The thing in it, or empty for the one the file offers by default.
    pub prim: String,
}

#[derive(Clone, Debug, Default)]
pub struct Property {
    pub value: Option<Value>,
    /// Values at moments, earliest first.
    pub samples: Vec<(f64, Value)>,
    /// What a relationship points at, or what an attribute is fed from.
    pub targets: ListEdit<String>,
    /// `interpolation`, `elementSize` and the like.
    pub metadata: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Specifier {
    /// The thing exists.
    Def,
    /// Changes to a thing that exists elsewhere.
    #[default]
    Over,
    /// A pattern for other things to inherit.
    Class,
}

/// One thing in a file, with everything under it.
#[derive(Clone, Debug, Default)]
pub struct Prim {
    pub specifier: Specifier,
    /// `Mesh`, `Xform` and so on, or empty.
    pub kind: String,
    pub metadata: BTreeMap<String, Value>,
    pub properties: BTreeMap<String, Property>,
    pub children: BTreeMap<String, Prim>,
    /// Where it comes among its parent's children.
    pub place: usize,
    pub references: ListEdit<Reference>,
    pub payloads: ListEdit<Reference>,
    pub inherits: ListEdit<Reference>,
    pub specializes: ListEdit<Reference>,
    /// Which variant of each set is chosen.
    pub selections: BTreeMap<String, String>,
    /// What each variant of each set adds.
    pub variants: BTreeMap<String, BTreeMap<String, Prim>>,
}

impl Prim {
    /// The child of that name, made if there is none.
    pub fn child_mut(&mut self, name: &str) -> &mut Prim {
        let place = self.children.len();
        self.children.entry(name.into()).or_insert_with(|| Prim {
            place,
            ..Prim::default()
        })
    }

    /// The prim at a path below this one, such as `/Set/Table`.
    pub fn at(&self, path: &str) -> Option<&Prim> {
        path.split('/')
            .filter(|name| !name.is_empty())
            .try_fold(self, |prim, name| prim.children.get(name))
    }
}

/// One file. The root holds the file's own metadata and its top things.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub root: Prim,
    /// Files this one is laid over, strongest first.
    pub sublayers: Vec<String>,
}

/// Put a path written relative to a prim in full. `base` is the prim's own.
pub fn absolute(path: &str, base: &str) -> String {
    if path.starts_with('/') {
        return path.into();
    }
    let mut base: Vec<&str> = base.split('/').filter(|name| !name.is_empty()).collect();
    let mut rest = path;
    loop {
        if let Some(after) = rest.strip_prefix("../") {
            base.pop();
            rest = after;
        } else if let Some(after) = rest.strip_prefix("./") {
            rest = after;
        } else {
            break;
        }
    }
    if rest == ".." {
        base.pop();
        rest = "";
    }
    let mut whole = base
        .iter()
        .map(|name| format!("/{name}"))
        .collect::<String>();
    if rest.starts_with('.') {
        // A property of the prim itself.
        whole.push_str(rest);
    } else if !rest.is_empty() {
        whole.push('/');
        whole.push_str(rest);
    }
    if whole.is_empty() { "/".into() } else { whole }
}
