//! Resolves parsed Go declarations into greenpack structs: field types,
//! keys and zids, by the rules Go greenpack v0.544.0 applies.

use std::collections::{HashMap, HashSet};

use crate::lexer::Tok;
use crate::parser::{ConstSpec, FieldDecl, File, TypeExpr, TypeSpec};

/// A field's type, as greenpack encodes it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    /// uint8..uint64 (`byte` is 8 bits with the clue `byt`).
    Uint {
        bits: u8,
        clue: &'static str,
    },
    Bool,
    Str,
    /// `[]byte`
    Bin,
    /// `[N]byte`
    ByteArray(usize),
    Time,
    Duration,
    /// A struct declared in the schema.
    Struct(String),
    Slice(Box<Ty>),
    Map(String, Box<Ty>),
    /// A named non-struct type: encoded as its underlying type, keyed `rct`.
    Named(String, Box<Ty>),
    /// `struct{}`: holds a zid, never written.
    Placeholder,
}

impl Ty {
    /// The key clue greenpack gives a field of this type.
    pub fn clue(&self) -> &'static str {
        match self {
            Ty::Uint { clue, .. } => clue,
            Ty::Bool => "boo",
            Ty::Str => "str",
            Ty::Bin => "bin",
            Ty::ByteArray(_) => "ary",
            Ty::Time => "tim",
            Ty::Duration => "dur",
            Ty::Struct(_) | Ty::Named(..) | Ty::Placeholder => "rct",
            Ty::Slice(_) => "slc",
            Ty::Map(..) => "map",
        }
    }

    /// The type with named types replaced by their underlying types.
    pub fn underlying(&self) -> &Ty {
        match self {
            Ty::Named(_, u) => u.underlying(),
            t => t,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    /// The Go field name.
    pub go_name: String,
    /// The full key, e.g. `BankID_zid05_ary`.
    pub key: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct Struct {
    pub name: String,
    /// Go's field table, in its order: the zid fields by zid, then any
    /// excluded fields (`msg:"-"`, negative zid) as placeholders. Without
    /// zids, source order with excluded fields in place.
    pub fields: Vec<Field>,
    pub has_zids: bool,
    /// How many fields have zids (0 without zids).
    pub num_zids: usize,
}

#[derive(Clone, Debug)]
pub struct NamedType {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct Const {
    pub name: String,
    pub bits: u8,
    pub value: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub package: String,
    pub named: Vec<NamedType>,
    pub structs: Vec<Struct>,
    pub consts: Vec<Const>,
}

/// Most fields a struct may have (the decoder's found-set is 256 bits).
pub const MAX_FIELDS: usize = 256;

struct Ctx<'a> {
    types: HashMap<&'a str, &'a TypeSpec>,
    consts: HashMap<&'a str, &'a ConstSpec>,
    time_pkg: HashSet<&'a str>,
}

fn exported(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_uppercase())
}

/// Builds the schema from one or more files of the same package.
pub fn build(files: &[File]) -> Result<Schema, String> {
    let mut ctx = Ctx {
        types: HashMap::new(),
        consts: HashMap::new(),
        time_pkg: HashSet::new(),
    };
    let mut schema = Schema::default();
    for f in files {
        if schema.package.is_empty() {
            schema.package = f.package.clone();
        } else if schema.package != f.package {
            return Err(format!(
                "files of different packages: {} and {}",
                schema.package, f.package
            ));
        }
        for t in &f.types {
            if ctx.types.insert(&t.name, t).is_some() {
                return Err(format!("type {} declared twice", t.name));
            }
        }
        for c in &f.consts {
            if c.name != "_" {
                ctx.consts.insert(&c.name, c);
            }
        }
        for (local, path) in &f.imports {
            if path == "time" {
                ctx.time_pkg.insert(local);
            }
        }
    }
    for f in files {
        for t in &f.types {
            if !exported(&t.name) || t.generic || t.alias {
                continue;
            }
            match &t.ty {
                TypeExpr::Struct(fields) => schema.structs.push(ctx.strukt(&t.name, fields)?),
                other => {
                    // Exported named types are emitted when encodable;
                    // others (funcs, maps, ...) are left out.
                    if let Ok(ty) = ctx.resolve(other, &t.name, 0) {
                        schema.named.push(NamedType {
                            name: t.name.clone(),
                            ty,
                        });
                    }
                }
            }
        }
        for c in &f.consts {
            if !exported(&c.name) {
                continue;
            }
            let bits = match c.ty.as_ref().and_then(|t| ctx.resolve(t, &c.name, 0).ok()) {
                Some(ty) => match ty.underlying() {
                    Ty::Uint { bits, .. } => *bits,
                    _ => continue,
                },
                None => continue,
            };
            if let Some(v) = ctx.eval_const(&c.name, 0)
                && v >= 0
                && (bits == 64 || v < 1i128 << bits)
                && v <= u64::MAX as i128
            {
                schema.consts.push(Const {
                    name: c.name.clone(),
                    bits,
                    value: v as u64,
                });
            }
        }
    }
    Ok(schema)
}

/// Go's `reflect.StructTag.Get`.
pub fn tag_get(tag: &str, key: &str) -> Option<String> {
    let mut t = tag;
    loop {
        t = t.trim_start_matches(' ');
        if t.is_empty() {
            return None;
        }
        let colon = t.find(':')?;
        let name = &t[..colon];
        if name.is_empty() || name.contains([' ', '"']) || !t[colon + 1..].starts_with('"') {
            return None;
        }
        let rest = &t[colon + 2..];
        let mut end = None;
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 2,
                b'"' => {
                    end = Some(i);
                    break;
                }
                _ => i += 1,
            }
        }
        let end = end?;
        if name == key {
            return Some(rest[..end].replace("\\\"", "\"").replace("\\\\", "\\"));
        }
        t = &rest[end + 1..];
    }
}

impl<'a> Ctx<'a> {
    fn strukt(&self, name: &str, decls: &[FieldDecl]) -> Result<Struct, String> {
        #[derive(PartialEq)]
        enum Entry {
            Zid(i64),
            NoZid,
            Excluded,
        }
        let mut fields: Vec<(Entry, Field)> = Vec::new();
        for d in decls {
            let at = |f: &str| format!("{name}.{f} (line {})", d.line);
            if d.names.is_empty() {
                return Err(format!("{}: embedded fields are not supported", at("<embedded>")));
            }
            let tag = d.tag.clone().unwrap_or_default();
            let msg = tag_get(&tag, "msg").unwrap_or_default();
            let mut parts = msg.split(',');
            let rename = parts.next().unwrap_or("").trim().to_string();
            // Excluded fields stay in Go's field table as placeholders.
            let excluded = |fields: &mut Vec<(Entry, Field)>| {
                for n in d.names.iter().filter(|n| exported(n)) {
                    fields.push((
                        Entry::Excluded,
                        Field {
                            go_name: n.clone(),
                            key: String::new(),
                            ty: Ty::Placeholder,
                        },
                    ));
                }
            };
            if rename == "-" {
                excluded(&mut fields);
                continue;
            }
            // deprecated, as msg:",deprecated" or deprecated:"true", is
            // accepted and changes nothing, as in Go greenpack (where it is
            // only schema metadata). Retiring a field is its type struct{}.
            for opt in parts {
                match opt.trim() {
                    "" | "omitempty" | "deprecated" => {}
                    o => {
                        return Err(format!(
                            "{}: msg tag option {o:?} is not supported",
                            at(&d.names[0])
                        ));
                    }
                }
            }
            let zid = match tag_get(&tag, "zid") {
                None => None,
                Some(z) => {
                    let z = z.trim();
                    if z.starts_with('-') {
                        excluded(&mut fields);
                        continue;
                    }
                    let v: i64 = z
                        .parse()
                        .map_err(|_| format!("{}: bad zid {z:?}", at(&d.names[0])))?;
                    if d.names.len() > 1 {
                        return Err(format!(
                            "{}: one zid on several fields; give each field its own line and zid",
                            at(&d.names[0])
                        ));
                    }
                    Some(v)
                }
            };
            for n in &d.names {
                if !exported(n) {
                    continue;
                }
                let ty = match &d.ty {
                    TypeExpr::Struct(f) if f.is_empty() => Ty::Placeholder,
                    t => self.resolve(t, &at(n), 0)?,
                };
                let wire = if rename.is_empty() {
                    n.clone()
                } else {
                    rename.clone()
                };
                let e = match zid {
                    Some(z) => Entry::Zid(z),
                    None => Entry::NoZid,
                };
                fields.push((
                    e,
                    Field {
                        go_name: n.clone(),
                        key: wire,
                        ty,
                    },
                ));
            }
        }
        let has_zids = fields.iter().any(|f| matches!(f.0, Entry::Zid(_)));
        let mut num_zids = 0;
        if has_zids {
            let (mut zf, ex): (Vec<_>, Vec<_>) = fields.into_iter().partition(|f| f.0 != Entry::Excluded);
            zf.sort_by_key(|f| match f.0 {
                Entry::Zid(z) => z,
                _ => -1,
            });
            for (i, (e, f)) in zf.iter().enumerate() {
                match e {
                    Entry::Zid(z) if *z == i as i64 => {}
                    Entry::Zid(z) if i == 0 => {
                        return Err(format!(
                            "{name}: zids must start at 0; lowest is {z} on {}",
                            f.go_name
                        ));
                    }
                    Entry::Zid(z) => {
                        return Err(format!(
                            "{name}: gap or duplicate in zids (saw {z}, expected {i}) near {}",
                            f.go_name
                        ));
                    }
                    _ => {
                        return Err(format!(
                            "{name}: field {} has no zid; either every field has one or none does",
                            f.go_name
                        ));
                    }
                }
            }
            num_zids = zf.len();
            fields = zf;
            fields.extend(ex);
        }
        if fields.len() > MAX_FIELDS {
            return Err(format!("{name}: more than {MAX_FIELDS} fields"));
        }
        let fields = fields
            .into_iter()
            .map(|(e, mut f)| {
                f.key = match (e, &f.ty) {
                    (_, Ty::Placeholder) => String::new(),
                    (Entry::Zid(z), _) => format!("{}_zid{:02}_{}", f.key, z, f.ty.clue()),
                    _ => format!("{}__{}", f.key, f.ty.clue()),
                };
                f
            })
            .collect();
        Ok(Struct {
            name: name.to_string(),
            fields,
            has_zids,
            num_zids,
        })
    }

    fn resolve(&self, t: &TypeExpr, at: &str, depth: usize) -> Result<Ty, String> {
        if depth > 32 {
            return Err(format!("{at}: type definitions nest too deeply (a cycle?)"));
        }
        let unsupported = |what: &str| {
            Err(format!(
                "{at}: {what} is not supported by greenpack-rs (see PLAN.md §2)"
            ))
        };
        match t {
            TypeExpr::Name(n) => match n.as_str() {
                "uint8" => Ok(Ty::Uint { bits: 8, clue: "u08" }),
                "byte" => Ok(Ty::Uint { bits: 8, clue: "byt" }),
                "uint16" => Ok(Ty::Uint {
                    bits: 16,
                    clue: "u16",
                }),
                "uint32" => Ok(Ty::Uint {
                    bits: 32,
                    clue: "u32",
                }),
                "uint64" => Ok(Ty::Uint {
                    bits: 64,
                    clue: "u64",
                }),
                "bool" => Ok(Ty::Bool),
                "string" => Ok(Ty::Str),
                "int" | "int8" | "int16" | "int32" | "int64" | "rune" | "uint" | "uintptr" | "float32"
                | "float64" | "complex64" | "complex128" | "any" | "error" => {
                    unsupported(&format!("type {n}"))
                }
                _ => {
                    let Some(spec) = self.types.get(n.as_str()) else {
                        return Err(format!("{at}: unknown type {n} (not declared in the schema)"));
                    };
                    if spec.generic {
                        return unsupported("a generic type");
                    }
                    if spec.alias {
                        return unsupported(&format!("type alias {n}"));
                    }
                    match &spec.ty {
                        TypeExpr::Struct(f) if f.is_empty() => Ok(Ty::Placeholder),
                        TypeExpr::Struct(_) => {
                            if !exported(n) {
                                return unsupported(&format!("unexported struct type {n}"));
                            }
                            Ok(Ty::Struct(n.clone()))
                        }
                        u => Ok(Ty::Named(n.clone(), Box::new(self.resolve(u, at, depth + 1)?))),
                    }
                }
            },
            TypeExpr::Qualified(p, n) if self.time_pkg.contains(p.as_str()) && n == "Time" => Ok(Ty::Time),
            TypeExpr::Qualified(p, n) if self.time_pkg.contains(p.as_str()) && n == "Duration" => {
                Ok(Ty::Duration)
            }
            TypeExpr::Qualified(p, n) => unsupported(&format!("type {p}.{n}")),
            TypeExpr::Slice(e) => match &**e {
                TypeExpr::Name(n) if n == "byte" => Ok(Ty::Bin),
                TypeExpr::Name(n) if n == "uint8" => {
                    unsupported("[]uint8 (greenpack writes it as an array of integers; use []byte)")
                }
                e => match self.resolve(e, at, depth + 1)? {
                    Ty::Placeholder => unsupported("a slice of struct{}"),
                    t => Ok(Ty::Slice(Box::new(t))),
                },
            },
            TypeExpr::Array(len, e) => {
                if !matches!(&**e, TypeExpr::Name(n) if n == "byte") {
                    return unsupported("an array of anything but byte ([N]byte)");
                }
                let n = self
                    .eval(len, 0, 0)
                    .ok_or(format!("{at}: cannot evaluate the array length"))?;
                usize::try_from(n)
                    .map(Ty::ByteArray)
                    .map_err(|_| format!("{at}: bad array length {n}"))
            }
            TypeExpr::Struct(f) if f.is_empty() => Ok(Ty::Placeholder),
            TypeExpr::Struct(_) => unsupported("an anonymous struct"),
            TypeExpr::Ptr(_) => unsupported("a pointer"),
            TypeExpr::Map(k, v) => {
                let TypeExpr::Name(name) = &**k else {
                    return unsupported("a map key");
                };
                if !matches!(
                    name.as_str(),
                    "string"
                        | "byte"
                        | "int"
                        | "int8"
                        | "int16"
                        | "int32"
                        | "int64"
                        | "uint"
                        | "uint8"
                        | "uint16"
                        | "uint32"
                        | "uint64"
                ) {
                    return unsupported("a map key");
                }
                let value = self.resolve(v, at, depth + 1)?;
                if matches!(value.underlying(), Ty::Placeholder) {
                    return unsupported("a map value");
                }
                Ok(Ty::Map(name.clone(), Box::new(value)))
            }
            TypeExpr::Other(w) => unsupported(w),
        }
    }

    fn eval_const(&self, name: &str, depth: usize) -> Option<i128> {
        let c = self.consts.get(name)?;
        if depth > 32 {
            return None;
        }
        self.eval(&c.expr, c.iota, depth + 1)
    }

    /// Evaluates a constant integer expression.
    fn eval(&self, toks: &[Tok], iota: i128, depth: usize) -> Option<i128> {
        let mut e = Eval {
            t: toks,
            i: 0,
            iota,
            ctx: self,
            depth,
        };
        let v = e.expr(0)?;
        (e.i == toks.len()).then_some(v)
    }
}

struct Eval<'a, 'b> {
    t: &'a [Tok],
    i: usize,
    iota: i128,
    ctx: &'a Ctx<'b>,
    depth: usize,
}

impl Eval<'_, '_> {
    fn op(&self) -> Option<(&'static str, u8)> {
        match self.t.get(self.i)? {
            Tok::Punct(p) => {
                let prec = match *p {
                    "*" | "/" | "%" | "<<" | ">>" | "&" | "&^" => 5,
                    "+" | "-" | "|" | "^" => 4,
                    _ => return None,
                };
                Some((p, prec))
            }
            _ => None,
        }
    }

    fn expr(&mut self, min: u8) -> Option<i128> {
        let mut l = self.unary()?;
        while let Some((op, prec)) = self.op() {
            if prec <= min {
                break;
            }
            self.i += 1;
            let r = self.expr(prec)?;
            l = match op {
                "*" => l.checked_mul(r)?,
                "/" => l.checked_div(r)?,
                "%" => l.checked_rem(r)?,
                "<<" => l.checked_shl(u32::try_from(r).ok()?)?,
                ">>" => l.checked_shr(u32::try_from(r).ok()?)?,
                "&" => l & r,
                "&^" => l & !r,
                "+" => l.checked_add(r)?,
                "-" => l.checked_sub(r)?,
                "|" => l | r,
                "^" => l ^ r,
                _ => return None,
            };
        }
        Some(l)
    }

    fn unary(&mut self) -> Option<i128> {
        match self.t.get(self.i)?.clone() {
            Tok::Punct("-") => {
                self.i += 1;
                self.unary()?.checked_neg()
            }
            Tok::Punct("+") => {
                self.i += 1;
                self.unary()
            }
            Tok::Punct("^") => {
                self.i += 1;
                Some(!self.unary()?)
            }
            Tok::Punct("(") => {
                self.i += 1;
                let v = self.expr(0)?;
                (self.t.get(self.i)? == &Tok::Punct(")")).then_some(())?;
                self.i += 1;
                Some(v)
            }
            Tok::Int(v) => {
                self.i += 1;
                v
            }
            Tok::Ident(n) => {
                self.i += 1;
                if self.t.get(self.i) == Some(&Tok::Punct("(")) {
                    // A conversion such as uint8(3).
                    return self.unary();
                }
                if n == "iota" {
                    Some(self.iota)
                } else {
                    self.ctx.eval_const(&n, self.depth)
                }
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn schema(src: &str) -> Result<Schema, String> {
        build(&[parse(src).unwrap()])
    }

    #[test]
    fn keys_and_clues() {
        let s = schema(
            r#"package p
import "time"
const N = 1 << 2
const (
	KindA Kind = 0x20 + iota
	KindB
)
type Kind uint8
type Pair struct { A uint8 `zid:"0"` }
type T struct {
	K   Kind          `zid:"1"`
	P   Pair          `zid:"0"`
	F   [N]byte       `zid:"2"`
	BB  [][]byte      `zid:"3"`
	T   time.Time     `zid:"4"`
	D   time.Duration `zid:"5"`
	By  byte          `zid:"6"`
	Old struct{}      `zid:"7"`
	R   string        `zid:"8" msg:"renamed"`
	Gone uint8        `msg:"-"`
	hidden uint8
}
type NoZ struct { A uint8; B string }
"#,
        )
        .unwrap();
        let t = &s.structs[1];
        let keys: Vec<&str> = t.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "P_zid00_rct",
                "K_zid01_rct",
                "F_zid02_ary",
                "BB_zid03_slc",
                "T_zid04_tim",
                "D_zid05_dur",
                "By_zid06_byt",
                "",
                "renamed_zid08_str",
                ""
            ]
        );
        assert_eq!(t.fields[2].ty, Ty::ByteArray(4));
        assert_eq!(s.structs[2].fields[1].key, "B__str");
        assert_eq!(s.consts.iter().map(|c| c.value).collect::<Vec<_>>(), [0x20, 0x21]);
    }

    #[test]
    fn zid_errors() {
        for (src, want) in [
            ("type A struct { X uint8 `zid:\"1\"` }", "start at 0"),
            (
                "type A struct { X uint8 `zid:\"0\"`; Y uint8 `zid:\"0\"` }",
                "gap or duplicate",
            ),
            ("type A struct { X uint8 `zid:\"0\"`; Y uint8 }", "no zid"),
            ("type A struct { X, Y uint8 `zid:\"0\"` }", "one zid on several"),
            ("type A struct { X int64 `zid:\"0\"` }", "not supported"),
            ("type A struct { X []uint8 `zid:\"0\"` }", "use []byte"),
            ("type A struct { X *A `zid:\"0\"` }", "pointer"),
        ] {
            let e = schema(&format!("package p\n{src}\n")).unwrap_err();
            assert!(e.contains(want), "{src}: {e}");
        }
    }

    #[test]
    fn struct_tags() {
        assert_eq!(
            tag_get(r#"zid:"3" msg:"a,omitempty""#, "msg").as_deref(),
            Some("a,omitempty")
        );
        assert_eq!(tag_get(r#"zid:"3""#, "msg"), None);
    }
}
