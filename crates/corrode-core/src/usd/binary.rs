//! Reading `.usdc`, USD's binary form (known as "crate").
//!
//! The file is a set of tables: words, fields (a word and a value), sets
//! of fields, paths, and specs (a path and its set of fields). Values are
//! 64 bits each, holding either the value itself or where it is stored.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::layer::{Layer, ListEdit, Prim, Property, Reference, Specifier, Value};

const CUT_SHORT: &str = "the file is damaged or cut short";
/// More things in one table than any file that fits in memory would have.
const MAX_COUNT: usize = 1 << 28;
const MAX_DEPTH: usize = 64;

type Result<T> = std::result::Result<T, String>;

pub fn parse(bytes: &[u8]) -> Result<Layer> {
    File::open(bytes)?.layer()
}

#[derive(Clone)]
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count).ok_or(CUT_SHORT)?;
        let taken = self.bytes.get(self.at..end).ok_or(CUT_SHORT)?;
        self.at = end;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("as many bytes as asked"))
    }

    fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_le_bytes)
    }

    /// A count of things that take at least `each` bytes, or at least that
    /// many eighths of a byte when packed.
    fn count(&mut self) -> Result<usize> {
        let count = usize::try_from(self.u64()?).map_err(|_| CUT_SHORT)?;
        if count > MAX_COUNT {
            return Err(CUT_SHORT.into());
        }
        Ok(count)
    }

    /// Whole numbers stored as steps from one to the next.
    fn packed_ints(&mut self, count: usize, wide: bool) -> Result<Vec<i64>> {
        let size = self.count()?;
        let packed = self.take(size)?;
        let width = if wide { 8 } else { 4 };
        let codes = count.div_ceil(4);
        let unpacked = unpack(packed, width + codes + count * width)?;
        let mut reader = Reader {
            bytes: &unpacked,
            at: 0,
        };
        let mut signed = |width: usize| -> Result<i64> {
            let mut bytes = [0; 8];
            bytes[..width].copy_from_slice(reader.take(width)?);
            let shift = 64 - 8 * width as u32;
            Ok((i64::from_le_bytes(bytes) << shift) >> shift)
        };
        let common = signed(width)?;
        let codes: Vec<u8> = (0..codes)
            .map(|_| signed(1).map(|code| code as u8))
            .collect::<Result<_>>()?;
        let mut value = 0_i64;
        (0..count)
            .map(|index| {
                let step = match (codes[index / 4] >> (2 * (index % 4))) & 3 {
                    0 => common,
                    code => signed((width / 8).max(1) << (code - 1) << usize::from(wide))?,
                };
                value = value.wrapping_add(step);
                if !wide {
                    value = i64::from(value as i32);
                }
                Ok(value)
            })
            .collect()
    }
}

/// Undo the compression: one LZ4 block, or several with their sizes.
fn unpack(packed: &[u8], limit: usize) -> Result<Vec<u8>> {
    let (&chunks, rest) = packed.split_first().ok_or(CUT_SHORT)?;
    let mut output = Vec::new();
    if chunks == 0 {
        unpack_block(rest, limit, &mut output)?;
        return Ok(output);
    }
    let mut reader = Reader { bytes: rest, at: 0 };
    for _ in 0..chunks {
        let size = reader.u32()? as usize;
        let block = reader.take(size)?;
        let mut chunk = Vec::new();
        unpack_block(block, limit - output.len(), &mut chunk)?;
        output.extend(chunk);
    }
    Ok(output)
}

fn unpack_block(block: &[u8], limit: usize, output: &mut Vec<u8>) -> Result<()> {
    let mut reader = Reader {
        bytes: block,
        at: 0,
    };
    let length = |reader: &mut Reader, nibble: u8| -> Result<usize> {
        let mut length = usize::from(nibble);
        if nibble == 15 {
            loop {
                let [more] = reader.array()?;
                length += usize::from(more);
                if more != 255 {
                    break;
                }
            }
        }
        Ok(length)
    };
    while reader.at < block.len() {
        let [token] = reader.array()?;
        let literal = length(&mut reader, token >> 4)?;
        output.extend_from_slice(reader.take(literal)?);
        if reader.at == block.len() {
            break;
        }
        let back = usize::from(u16::from_le_bytes(reader.array()?));
        let run = length(&mut reader, token & 15)? + 4;
        if back == 0 || back > output.len() || output.len() + run > limit {
            return Err(CUT_SHORT.into());
        }
        let from = output.len() - back;
        for index in from..from + run {
            output.push(output[index]);
        }
    }
    if output.len() > limit {
        return Err(CUT_SHORT.into());
    }
    Ok(())
}

/// How a number is stored.
#[derive(Clone, Copy)]
enum Number {
    Half,
    Float,
    Double,
    Int,
}

impl Number {
    fn size(self) -> usize {
        match self {
            Self::Half => 2,
            Self::Float | Self::Int => 4,
            Self::Double => 8,
        }
    }

    fn read(self, reader: &mut Reader) -> Result<f64> {
        Ok(match self {
            Self::Half => f64::from(crate::exr::f32_from_half(u16::from_le_bytes(
                reader.array()?,
            ))),
            Self::Float => f64::from(f32::from_le_bytes(reader.array()?)),
            Self::Double => f64::from_le_bytes(reader.array()?),
            Self::Int => f64::from(i32::from_le_bytes(reader.array()?)),
        })
    }
}

/// For the types made of several numbers: how many, and how each is kept.
fn parts(kind: u8) -> Option<(usize, Number)> {
    use Number::{Double, Float, Half, Int};
    Some(match kind {
        7 => (1, Half),
        8 => (1, Float),
        9 | 56 => (1, Double),
        13 => (4, Double),
        14 => (9, Double),
        15 => (16, Double),
        16 => (4, Double),
        17 => (4, Float),
        18 => (4, Half),
        19 => (2, Double),
        20 => (2, Float),
        21 => (2, Half),
        22 => (2, Int),
        23 => (3, Double),
        24 => (3, Float),
        25 => (3, Half),
        26 => (3, Int),
        27 => (4, Double),
        28 => (4, Float),
        29 => (4, Half),
        30 => (4, Int),
        _ => return None,
    })
}

/// Quaternions are stored with the real part last but written with it
/// first; hold them as written.
fn real_first(kind: u8, mut numbers: Vec<f64>) -> Vec<f64> {
    if matches!(kind, 16..=18) {
        for quaternion in numbers.as_chunks_mut::<4>().0 {
            quaternion.rotate_right(1);
        }
    }
    numbers
}

/// What a field holds. Most are plain values; the rest say how files are
/// put together.
enum Field {
    Value(Value),
    References(ListEdit<Reference>),
    Paths(ListEdit<String>),
    Selections(BTreeMap<String, String>),
    Samples(Vec<(f64, Value)>),
}

struct File<'a> {
    bytes: &'a [u8],
    version: (u8, u8),
    words: Vec<Arc<str>>,
    strings: Vec<u32>,
    paths: Vec<String>,
    fields: Vec<(usize, u64)>,
    sets: Vec<i64>,
    /// Path, first field in `sets`, and what it is.
    specs: Vec<[i64; 3]>,
}

impl<'a> File<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        let mut reader = Reader { bytes, at: 0 };
        if reader.take(8)? != b"PXR-USDC" {
            return Err("this is not a .usdc file".into());
        }
        let version: [u8; 8] = reader.array()?;
        let version = (version[0], version[1]);
        if version < (0, 4) || version.0 > 0 {
            return Err(format!(
                "version {}.{} of the .usdc format is not supported",
                version.0, version.1
            ));
        }
        reader.at = usize::try_from(reader.u64()?).map_err(|_| CUT_SHORT)?;
        let mut sections = BTreeMap::new();
        for _ in 0..reader.count()? {
            let name: [u8; 16] = reader.array()?;
            let start = usize::try_from(reader.u64()?).map_err(|_| CUT_SHORT)?;
            reader.u64()?;
            let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
            sections.insert(name.to_vec(), start);
        }
        let section = |name: &str| -> Result<Reader<'a>> {
            let at = *sections.get(name.as_bytes()).ok_or(CUT_SHORT)?;
            Ok(Reader { bytes, at })
        };

        let mut file = Self {
            bytes,
            version,
            words: Vec::new(),
            strings: Vec::new(),
            paths: Vec::new(),
            fields: Vec::new(),
            sets: Vec::new(),
            specs: Vec::new(),
        };

        let mut reader = section("TOKENS")?;
        let count = reader.count()?;
        let (unpacked, packed) = (reader.count()?, reader.count()?);
        let text = unpack(reader.take(packed)?, unpacked)?;
        file.words = text
            .split(|&byte| byte == 0)
            .take(count)
            .map(|word| String::from_utf8_lossy(word).into())
            .collect();

        let mut reader = section("STRINGS")?;
        for _ in 0..reader.count()? {
            file.strings.push(reader.u32()?);
        }

        let mut reader = section("FIELDS")?;
        let count = reader.count()?;
        let names = reader.packed_ints(count, false)?;
        let packed = reader.count()?;
        let values = unpack(reader.take(packed)?, count * 8)?;
        let mut values = Reader {
            bytes: &values,
            at: 0,
        };
        for name in names {
            file.fields.push((name as usize, values.u64()?));
        }

        let mut reader = section("FIELDSETS")?;
        let count = reader.count()?;
        file.sets = reader.packed_ints(count, false)?;

        let mut reader = section("PATHS")?;
        let total = reader.count()?;
        let count = reader.count()?;
        let indices = reader.packed_ints(count, false)?;
        let names = reader.packed_ints(count, false)?;
        let jumps = reader.packed_ints(count, false)?;
        file.build_paths(total, &indices, &names, &jumps)?;

        let mut reader = section("SPECS")?;
        let count = reader.count()?;
        let paths = reader.packed_ints(count, false)?;
        let sets = reader.packed_ints(count, false)?;
        let kinds = reader.packed_ints(count, false)?;
        for index in 0..count {
            file.specs.push([paths[index], sets[index], kinds[index]]);
        }
        Ok(file)
    }

    /// Paths are stored as a tree: each entry is one more name on its
    /// parent's path, and says where its next sibling is.
    fn build_paths(
        &mut self,
        total: usize,
        indices: &[i64],
        names: &[i64],
        jumps: &[i64],
    ) -> Result<()> {
        self.paths = vec![String::new(); total];
        let mut visited = vec![false; indices.len()];
        let mut waiting = vec![(0_usize, None::<String>)];
        while let Some((mut index, mut parent)) = waiting.pop() {
            while index < indices.len() {
                if std::mem::replace(&mut visited[index], true) {
                    return Err(CUT_SHORT.into());
                }
                let path = match &parent {
                    None => "/".to_owned(),
                    Some(parent) => {
                        let word = self.word(names[index].unsigned_abs() as usize)?;
                        if names[index] < 0 {
                            format!("{parent}.{word}")
                        } else if word.starts_with('{') || parent.ends_with(['/', '}']) {
                            format!("{parent}{word}")
                        } else {
                            format!("{parent}/{word}")
                        }
                    }
                };
                let slot = usize::try_from(indices[index]).ok();
                let slot = slot.and_then(|slot| self.paths.get_mut(slot));
                slot.ok_or(CUT_SHORT)?.clone_from(&path);

                let jump = jumps[index];
                let has_child = jump > 0 || jump == -1;
                let has_sibling = jump >= 0;
                if has_child {
                    if has_sibling {
                        waiting.push((index + jump as usize, parent));
                    }
                    parent = Some(path);
                } else if !has_sibling {
                    break;
                }
                index += 1;
            }
        }
        Ok(())
    }

    fn word(&self, index: usize) -> Result<Arc<str>> {
        Ok(self.words.get(index).ok_or(CUT_SHORT)?.clone())
    }

    fn string(&self, index: u32) -> Result<Arc<str>> {
        let word = self.strings.get(index as usize).ok_or(CUT_SHORT)?;
        self.word(*word as usize)
    }

    fn path(&self, index: u32) -> Result<String> {
        Ok(self.paths.get(index as usize).ok_or(CUT_SHORT)?.clone())
    }

    fn many<T>(
        &self,
        reader: &mut Reader,
        mut one: impl FnMut(&mut Reader) -> Result<T>,
    ) -> Result<Vec<T>> {
        (0..reader.count()?).map(|_| one(reader)).collect()
    }

    fn edit<T>(
        &self,
        reader: &mut Reader,
        mut one: impl FnMut(&mut Reader) -> Result<T>,
    ) -> Result<ListEdit<T>> {
        let [header] = reader.array()?;
        let mut edit = ListEdit::default();
        if header & 1 != 0 {
            edit.explicit = Some(Vec::new());
        }
        // The order they are stored in: the whole list, added, at the
        // front, at the back, removed, and an order for the rest.
        for bit in [1, 2, 5, 6, 3, 4] {
            if header & (1 << bit) == 0 {
                continue;
            }
            let items = self.many(reader, &mut one)?;
            match bit {
                1 => edit.explicit = Some(items),
                2 | 6 => edit.back.extend(items),
                5 => edit.front = items,
                3 => edit.removed = items,
                _ => {}
            }
        }
        Ok(edit)
    }

    fn reference(&self, reader: &mut Reader, payload: bool) -> Result<Reference> {
        let file = self.string(reader.u32()?)?.to_string();
        let prim = self.path(reader.u32()?)?;
        if !payload || self.version >= (0, 8) {
            // A shift and stretch of time.
            reader.take(16)?;
        }
        if !payload {
            for _ in 0..reader.count()? {
                reader.take(12)?;
            }
        }
        Ok(Reference {
            file,
            prim: if prim == "/" { String::new() } else { prim },
        })
    }

    fn field(&self, value: u64) -> Result<Field> {
        let kind = (value >> 48) as u8;
        let at = (value & 0xffff_ffff_ffff) as usize;
        let reader = &mut Reader {
            bytes: self.bytes,
            at,
        };
        Ok(match kind {
            34 => Field::Paths(self.edit(reader, |reader| self.path(reader.u32()?))?),
            35 => Field::References(self.edit(reader, |reader| self.reference(reader, false))?),
            55 => Field::References(self.edit(reader, |reader| self.reference(reader, true))?),
            47 => Field::References(ListEdit {
                explicit: Some(vec![self.reference(reader, true)?]),
                ..ListEdit::default()
            }),
            45 => Field::Selections(
                self.many(reader, |reader| {
                    let set = self.string(reader.u32()?)?.to_string();
                    Ok((set, self.string(reader.u32()?)?.to_string()))
                })?
                .into_iter()
                .collect(),
            ),
            46 => Field::Samples(self.samples(reader)?),
            _ => Field::Value(self.value(value, 0)?),
        })
    }

    /// Skip over what was written between here and a value, as far as the
    /// number here says. Reading goes on after the value.
    fn skip_to_value(reader: &mut Reader) -> Result<()> {
        let start = reader.at;
        let offset = i64::from_le_bytes(reader.array()?);
        let at = (start as i64).checked_add(offset).ok_or(CUT_SHORT)?;
        reader.at = usize::try_from(at).map_err(|_| CUT_SHORT)?;
        Ok(())
    }

    fn samples(&self, reader: &mut Reader) -> Result<Vec<(f64, Value)>> {
        Self::skip_to_value(reader)?;
        let times = self.value(reader.u64()?, 0)?;
        let times = times.numbers().unwrap_or_default();
        Self::skip_to_value(reader)?;
        let count = reader.count()?;
        if count != times.len() {
            return Err(CUT_SHORT.into());
        }
        times
            .into_iter()
            .map(|time| Ok((time, self.value(reader.u64()?, 0)?)))
            .collect()
    }

    fn value(&self, value: u64, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(CUT_SHORT.into());
        }
        let is_array = value >> 63 != 0;
        let is_inlined = value >> 62 & 1 != 0;
        let is_packed = value >> 61 & 1 != 0;
        let kind = (value >> 48) as u8;
        let payload = value & 0xffff_ffff_ffff;
        let mut reader = Reader {
            bytes: self.bytes,
            at: payload as usize,
        };
        if is_array {
            return self.array(kind, payload, is_packed, reader);
        }
        let small = payload as u32;
        Ok(match kind {
            1 => Value::Bool(small != 0),
            2 | 4 | 42..=44 => Value::Int(i64::from(small)),
            3 => Value::Int(i64::from(small as i32)),
            5 | 6 if is_inlined => Value::Int(i64::from(small as i32)),
            5 | 6 => Value::Int(reader.u64()? as i64),
            7 => Value::Float(f64::from(crate::exr::f32_from_half(small as u16))),
            8 => Value::Float(f64::from(f32::from_bits(small))),
            9 | 56 if is_inlined => Value::Float(f64::from(f32::from_bits(small))),
            9 | 56 => Value::Float(Number::Double.read(&mut reader)?),
            10 => Value::Text(self.string(small)?),
            11 => Value::Text(self.word(small as usize)?),
            12 => Value::Asset(self.word(small as usize)?),
            13..=30 => {
                let (count, number) = parts(kind).expect("every one of these has parts");
                let numbers: Vec<f64> = if !is_inlined {
                    (0..count)
                        .map(|_| number.read(&mut reader))
                        .collect::<Result<_>>()?
                } else if let 13..=15 = kind {
                    // Only the diagonal, in small whole numbers.
                    let side = kind as usize - 11;
                    let diagonal = small.to_le_bytes();
                    let cell = |index: usize| {
                        let on = index.is_multiple_of(side + 1);
                        f64::from(if on {
                            diagonal[index / (side + 1)] as i8
                        } else {
                            0
                        })
                    };
                    (0..count).map(cell).collect()
                } else if kind == 21 {
                    let halves = [small as u16, (small >> 16) as u16];
                    halves
                        .map(|half| f64::from(crate::exr::f32_from_half(half)))
                        .into()
                } else {
                    let bytes = small.to_le_bytes();
                    bytes[..count]
                        .iter()
                        .map(|&byte| f64::from(byte as i8))
                        .collect()
                };
                Value::Floats(real_first(kind, numbers).into())
            }
            31 if payload == 0 => Value::Dictionary(Arc::default()),
            31 => {
                let entries = self.many(&mut reader, |reader| {
                    let key = self.string(reader.u32()?)?.to_string();
                    Self::skip_to_value(reader)?;
                    Ok((key, self.value(reader.u64()?, depth + 1)?))
                })?;
                Value::Dictionary(Arc::new(entries.into_iter().collect()))
            }
            41 => {
                let words = self.many(&mut reader, |reader| self.word(reader.u32()? as usize))?;
                Value::Texts(words.into())
            }
            50 => {
                let words = self.many(&mut reader, |reader| self.string(reader.u32()?))?;
                Value::Texts(words.into())
            }
            48 => Value::Floats(
                self.many(&mut reader, |reader| Number::Double.read(reader))?
                    .into(),
            ),
            52 => {
                Self::skip_to_value(&mut reader)?;
                self.value(reader.u64()?, depth + 1)?
            }
            // Edits to lists of words, time shifts, and things newer than
            // this reader: none of them shape the scene.
            _ => Value::None,
        })
    }

    fn array(&self, kind: u8, at: u64, packed: bool, mut reader: Reader) -> Result<Value> {
        let count = if at == 0 {
            0
        } else {
            if self.version < (0, 5) {
                reader.u32()?;
            }
            if self.version < (0, 7) {
                reader.u32()? as usize
            } else {
                reader.count()?
            }
        };
        if count > MAX_COUNT {
            return Err(CUT_SHORT.into());
        }
        // Short lists are not worth packing, and are not.
        let packed = packed && count >= 16;
        Ok(match kind {
            1 | 2 => Value::Ints(reader.take(count)?.iter().map(|&b| i64::from(b)).collect()),
            3 | 4 if packed => Value::Ints(reader.packed_ints(count, false)?.into()),
            5 | 6 if packed => Value::Ints(reader.packed_ints(count, true)?.into()),
            3 | 4 => {
                let bytes = reader.take(count * 4)?.as_chunks::<4>().0;
                let ints = bytes.iter().map(|&b| i64::from(i32::from_le_bytes(b)));
                Value::Ints(ints.collect())
            }
            5 | 6 => {
                let bytes = reader.take(count * 8)?.as_chunks::<8>().0;
                Value::Ints(bytes.iter().map(|&b| i64::from_le_bytes(b)).collect())
            }
            10..=12 => {
                let words: Vec<Arc<str>> = (0..count)
                    .map(|_| {
                        let index = reader.u32()?;
                        if kind == 10 {
                            self.string(index)
                        } else {
                            self.word(index as usize)
                        }
                    })
                    .collect::<Result<_>>()?;
                Value::Texts(words.into())
            }
            7..=9 if packed => {
                let (_, number) = parts(kind).expect("a kind of number");
                let [code] = reader.array()?;
                let floats: Vec<f64> = match code {
                    b'i' => {
                        let ints = reader.packed_ints(count, false)?;
                        ints.into_iter().map(|value| value as f64).collect()
                    }
                    b't' => {
                        let size = reader.u32()? as usize;
                        if size > MAX_COUNT {
                            return Err(CUT_SHORT.into());
                        }
                        let table: Vec<f64> = (0..size)
                            .map(|_| number.read(&mut reader))
                            .collect::<Result<_>>()?;
                        reader
                            .packed_ints(count, false)?
                            .into_iter()
                            .map(|index| Ok(*table.get(index as usize).ok_or(CUT_SHORT)?))
                            .collect::<Result<_>>()?
                    }
                    _ => return Err(CUT_SHORT.into()),
                };
                Value::Floats(floats.into())
            }
            _ => match parts(kind) {
                Some((each, number)) => {
                    let total = count.checked_mul(each).ok_or(CUT_SHORT)?;
                    let bytes = reader.take(total.checked_mul(number.size()).ok_or(CUT_SHORT)?)?;
                    let mut reader = Reader { bytes, at: 0 };
                    let floats: Vec<f64> = (0..total)
                        .map(|_| number.read(&mut reader))
                        .collect::<Result<_>>()?;
                    Value::Floats(real_first(kind, floats).into())
                }
                None => Value::None,
            },
        })
    }

    fn layer(&self) -> Result<Layer> {
        let mut layer = Layer::default();
        layer.root.specifier = Specifier::Def;
        for &[path, set, _] in &self.specs {
            let path = self.path(path as u32)?;
            // Brackets mark what a target or a connection itself says.
            if path.contains('[') {
                continue;
            }
            let (prim, property) = locate(&mut layer.root, &path)?;
            let set = usize::try_from(set).map_err(|_| CUT_SHORT)?;
            let fields = self.sets.get(set..).ok_or(CUT_SHORT)?;
            for &field in fields.iter().take_while(|&&field| field >= 0) {
                let (name, value) = *self.fields.get(field as usize).ok_or(CUT_SHORT)?;
                let name = self.word(name)?;
                let field = self.field(value)?;
                match &property {
                    Some(property) => {
                        let property = prim.properties.entry(property.clone()).or_default();
                        set_property_field(property, &name, field);
                    }
                    None if path == "/" && &*name == "subLayers" => {
                        if let Field::Value(Value::Texts(files)) = field {
                            layer.sublayers = files.iter().map(ToString::to_string).collect();
                        }
                    }
                    None => set_prim_field(prim, &name, field),
                }
            }
        }
        sort_children(&mut layer.root);
        Ok(layer)
    }
}

/// The prim a path leads to, made on the way if need be, and the name of
/// the property if it is one.
fn locate<'p>(root: &'p mut Prim, path: &str) -> Result<(&'p mut Prim, Option<String>)> {
    let mut prim = root;
    let mut rest = path;
    let mut depth = 0;
    loop {
        depth += 1;
        if depth > 2 * MAX_DEPTH {
            return Err("things nested too deeply".into());
        }
        rest = rest.strip_prefix('/').unwrap_or(rest);
        if rest.is_empty() {
            return Ok((prim, None));
        }
        if let Some(property) = rest.strip_prefix('.') {
            return Ok((prim, Some(property.into())));
        }
        if let Some(choice) = rest.strip_prefix('{') {
            let (choice, after) = choice.split_once('}').ok_or(CUT_SHORT)?;
            let (set, name) = choice.split_once('=').ok_or(CUT_SHORT)?;
            rest = after;
            if name.is_empty() {
                // The set itself, which says nothing of use.
                return Ok((prim, Some(String::new())));
            }
            let variants = prim.variants.entry(set.into()).or_default();
            prim = variants.entry(name.into()).or_default();
            continue;
        }
        let end = rest.find(['/', '.', '{']).unwrap_or(rest.len());
        prim = prim.child_mut(&rest[..end]);
        rest = &rest[end..];
    }
}

fn set_property_field(property: &mut Property, name: &str, field: Field) {
    match (name, field) {
        ("default", Field::Value(value)) => property.value = Some(value),
        ("timeSamples", Field::Samples(samples)) => property.samples = samples,
        ("targetPaths" | "connectionPaths", Field::Paths(paths)) => property.targets = paths,
        (_, Field::Value(value)) => {
            property.metadata.insert(name.into(), value);
        }
        _ => {}
    }
}

fn set_prim_field(prim: &mut Prim, name: &str, field: Field) {
    match (name, field) {
        ("specifier", Field::Value(value)) => {
            prim.specifier = match value.number() {
                Some(0.0) => Specifier::Def,
                Some(2.0) => Specifier::Class,
                _ => Specifier::Over,
            };
        }
        ("typeName", Field::Value(value)) => prim.kind = value.text().unwrap_or_default().into(),
        ("references", Field::References(list)) => prim.references = list,
        ("payload", Field::References(list)) => prim.payloads = list,
        ("inheritPaths", Field::Paths(list)) => prim.inherits = within(list),
        ("specializes", Field::Paths(list)) => prim.specializes = within(list),
        ("variantSelection", Field::Selections(choices)) => prim.selections = choices,
        (_, Field::Value(value)) => {
            prim.metadata.insert(name.into(), value);
        }
        _ => {}
    }
}

/// Paths in the same file, as references to them.
fn within(list: ListEdit<String>) -> ListEdit<Reference> {
    let wrap = |paths: Vec<String>| -> Vec<Reference> {
        let wrap = |prim| Reference {
            file: String::new(),
            prim,
        };
        paths.into_iter().map(wrap).collect()
    };
    ListEdit {
        explicit: list.explicit.map(wrap),
        front: wrap(list.front),
        back: wrap(list.back),
        removed: wrap(list.removed),
    }
}

/// Number children in the order their parents give.
fn sort_children(prim: &mut Prim) {
    if let Some(Value::Texts(order)) = prim.metadata.remove("primChildren") {
        for (place, name) in order.iter().enumerate() {
            if let Some(child) = prim.children.get_mut(&**name) {
                child.place = place;
            }
        }
    }
    // The set's own entry, left by `locate`.
    prim.properties.remove("");
    let variants = prim.variants.values_mut().flat_map(BTreeMap::values_mut);
    for child in prim.children.values_mut().chain(variants) {
        sort_children(child);
    }
}
