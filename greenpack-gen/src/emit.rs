//! Emits Rust for a schema.

use std::collections::HashSet;
use std::fmt::Write;

use crate::model::{Schema, Struct, Ty};

/// `BankID` -> `bank_id`, `SigSLH192s` -> `sig_slh192s`, `EkMLKEM` ->
/// `ek_mlkem`.
pub fn snake(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &ch) in c.iter().enumerate() {
        if ch.is_uppercase() {
            let prev = if i > 0 { Some(c[i - 1]) } else { None };
            let next = c.get(i + 1).copied();
            let boundary = match prev {
                None | Some('_') => false,
                Some(p) if p.is_lowercase() || p.is_ascii_digit() => true,
                Some(p) if p.is_uppercase() => next.is_some_and(|n| n.is_lowercase()),
                _ => false,
            };
            // A run of capitals followed by digits then a lowercase letter
            // (SLH192s) stays together.
            if boundary && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// `KindClientHello` -> `KIND_CLIENT_HELLO`.
pub fn screaming(name: &str) -> String {
    snake(name).to_uppercase()
}

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "async",
    "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof",
    "unsized", "virtual", "yield", "try", "gen",
];

fn ident(name: String) -> String {
    if KEYWORDS.contains(&name.as_str()) {
        format!("r#{name}")
    } else {
        name
    }
}

fn key_type(k: &str) -> String {
    match k {
        "string" => "::greenpack::String".into(),
        "byte" => "u8".into(),
        "int" => "i64".into(),
        "uint" => "u64".into(),
        _ => k.replace("uint", "u").replace("int", "i"),
    }
}

fn rust_ty(t: &Ty) -> String {
    match t {
        Ty::Uint { bits, .. } => format!("u{bits}"),
        Ty::Bool => "bool".into(),
        Ty::Str => "::greenpack::String".into(),
        Ty::Bin => "::greenpack::Vec<u8>".into(),
        Ty::ByteArray(n) => format!("[u8; {n}]"),
        Ty::Time => "::greenpack::GoTime".into(),
        Ty::Duration => "::greenpack::GoDuration".into(),
        Ty::Struct(n) | Ty::Named(n, _) => n.clone(),
        Ty::Map(k, v) => format!("::greenpack::BTreeMap<{}, {}>", key_type(k), rust_ty(v)),
        Ty::Slice(e) => format!("::greenpack::Vec<{}>", rust_ty(e)),
        Ty::Placeholder => "()".into(),
    }
}

fn default_expr(t: &Ty) -> String {
    match t.underlying() {
        Ty::ByteArray(n) => format!("[0u8; {n}]"),
        Ty::Time => "::greenpack::GoTime::ZERO".into(),
        _ => "::core::default::Default::default()".into(),
    }
}

/// Code that writes the value of type `t` at `v`: a place expression, or
/// (when `is_ref`) an expression of type `&T`.
fn write_code(t: &Ty, v: &str, is_ref: bool) -> String {
    let r = if is_ref { v.to_string() } else { format!("&{v}") };
    match t.underlying() {
        Ty::Uint { bits: 64, .. } => format!("::greenpack::write_uint(out, {v});"),
        Ty::Uint { .. } => format!("::greenpack::write_uint(out, {v} as u64);"),
        Ty::Bool => format!("::greenpack::write_bool(out, {v});"),
        Ty::Str => format!("::greenpack::write_str(out, {r});"),
        Ty::Bin => format!("::greenpack::write_bin(out, {r});"),
        Ty::ByteArray(_) => format!("::greenpack::write_bin(out, &{v}[..]);"),
        Ty::Time => format!("::greenpack::write_time(out, {v});"),
        Ty::Duration => format!("::greenpack::write_duration(out, {v});"),
        Ty::Struct(_) => format!("::greenpack::Msg::encode({r}, out);"),
        Ty::Map(_, elem) => {
            let copy = matches!(
                elem.underlying(),
                Ty::Uint { .. } | Ty::Bool | Ty::Time | Ty::Duration
            );
            let inner = write_code(elem, if copy { "*e" } else { "e" }, !copy);
            format!(
                "::greenpack::write_map_header(out, {v}.len() as u32); for (k,e) in {v}.iter() {{ ::greenpack::MapKey::write_key(k,out); {inner} }}"
            )
        }
        Ty::Slice(e) => {
            let copy = matches!(
                e.underlying(),
                Ty::Uint { .. } | Ty::Bool | Ty::Time | Ty::Duration
            );
            let (pat, inner) = if copy {
                ("&e", write_code(e, "e", false))
            } else {
                ("e", write_code(e, "e", true))
            };
            format!(
                "::greenpack::write_array_header(out, {v}.len() as u32); for {pat} in {v}.iter() {{ {inner} }}"
            )
        }
        Ty::Named(..) | Ty::Placeholder => unreachable!(),
    }
}

/// Code that decodes into place `p` of type `t`.
fn read_code(t: &Ty, p: &str) -> String {
    match t.underlying() {
        Ty::Uint { bits, .. } => format!("{p} = r.read_u{bits}()?;"),
        Ty::Bool => format!("{p} = r.read_bool()?;"),
        Ty::Str => format!("{p} = r.read_string()?;"),
        Ty::Bin => format!("{p} = r.read_bin()?;"),
        Ty::ByteArray(_) => format!("r.read_exact(&mut {p})?;"),
        Ty::Time => format!("{p} = r.read_time()?;"),
        Ty::Duration => format!("{p} = r.read_duration()?;"),
        Ty::Struct(_) => format!("::greenpack::Msg::decode_into(&mut {p}, r)?;"),
        Ty::Map(_, elem) => {
            let ty = rust_ty(elem);
            let binding = match elem.underlying() {
                Ty::Struct(_) | Ty::ByteArray(_) | Ty::Slice(_) | Ty::Map(..) => {
                    format!("let mut item: {ty} = {};", default_expr(elem))
                }
                _ => format!("let item: {ty};"),
            };
            let inner = read_code(elem, "item");
            format!("r.read_map(&mut {p}, |r| {{ {binding} {inner} Ok(item) }})?;")
        }
        Ty::Slice(e) => format!(
            "r.read_slice(&mut {p}, |r, e| {{ {} Ok(()) }})?;",
            read_code(e, "*e")
        ),
        Ty::Named(..) | Ty::Placeholder => unreachable!(),
    }
}

/// An expression that is true when the writer omits the value at `v`.
fn empty_expr(t: &Ty, v: &str) -> String {
    match t.underlying() {
        Ty::Uint { .. } => format!("{v} == 0"),
        Ty::Bool => format!("!{v}"),
        Ty::Str | Ty::Bin | Ty::Slice(_) | Ty::Map(..) => format!("{v}.is_empty()"),
        Ty::ByteArray(n) => (*n == 0).to_string(),
        Ty::Time => format!("{v}.is_zero()"),
        Ty::Duration | Ty::Struct(_) => "false".into(),
        Ty::Placeholder => "true".into(),
        Ty::Named(..) => unreachable!(),
    }
}

/// A Rust byte-string literal.
fn bytes_lit(b: &[u8]) -> String {
    let mut s = String::from("b\"");
    for &c in b {
        match c {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7e => s.push(c as char),
            _ => {
                let _ = write!(s, "\\x{c:02x}");
            }
        }
    }
    s.push('"');
    s
}

/// The msgpack `str` encoding of a key.
fn encoded_key(key: &str) -> Vec<u8> {
    let k = key.as_bytes();
    let mut out = Vec::new();
    match k.len() {
        n @ 0..=31 => out.push(0xa0 | n as u8),
        n @ 32..=255 => out.extend([0xd9, n as u8]),
        n @ 256..=65535 => {
            out.push(0xda);
            out.extend((n as u16).to_be_bytes());
        }
        n => {
            out.push(0xdb);
            out.extend((n as u32).to_be_bytes());
        }
    }
    out.extend_from_slice(k);
    out
}

/// Generator options.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Also implement `greenpack::random::Random` (needs the runtime's
    /// `random` feature).
    pub random: bool,
}

/// An expression making a random value of type `t`, from `rng` and shape `s`.
fn random_expr(t: &Ty) -> String {
    match t.underlying() {
        Ty::Map(k, elem) => {
            let key = if k == "string" {
                "<::greenpack::String as ::greenpack::random::Random>::random(rng,s)".into()
            } else {
                format!("rng.next_u64() as {}", key_type(k))
            };
            format!(
                "::greenpack::random::random_vec(rng,s,|rng,s| ({key},{})).into_iter().collect()",
                random_expr(elem)
            )
        }
        Ty::Slice(e) => {
            let elem = match e.underlying() {
                Ty::Slice(_) | Ty::Map(..) => format!("|rng, s| {}", random_expr(e)),
                _ => format!("<{} as ::greenpack::random::Random>::random", rust_ty(e)),
            };
            format!("::greenpack::random::random_vec(rng, s, {elem})")
        }
        Ty::Named(..) | Ty::Placeholder => unreachable!(),
        _ => "::greenpack::random::Random::random(rng, s)".into(),
    }
}

pub fn emit(schema: &Schema, source: &str, opts: Options) -> Result<String, String> {
    let mut o = String::new();
    let _ = writeln!(o, "// Code generated by greenpack-rs from {source}. DO NOT EDIT.");
    let _ = writeln!(o, "// Go package {}.", schema.package);
    for c in &schema.consts {
        let _ = writeln!(o, "\n/// Go constant `{}`.", c.name);
        let _ = writeln!(
            o,
            "pub const {}: u{} = {:#x};",
            screaming(&c.name),
            c.bits,
            c.value
        );
    }
    for n in &schema.named {
        let _ = writeln!(
            o,
            "\n/// Go type `{}`; fields of this type are keyed `rct`.",
            n.name
        );
        let _ = writeln!(o, "pub type {} = {};", n.name, rust_ty(&n.ty));
    }
    for s in &schema.structs {
        emit_struct(&mut o, s, opts)?;
    }
    Ok(o)
}

fn emit_struct(o: &mut String, s: &Struct, opts: Options) -> Result<(), String> {
    let name = &s.name;
    let mut seen = HashSet::new();
    let rname: Vec<String> = s.fields.iter().map(|f| ident(snake(&f.go_name))).collect();
    for (f, r) in s.fields.iter().zip(&rname) {
        if f.ty != Ty::Placeholder && !seen.insert(r.clone()) {
            return Err(format!("{name}: two fields map to the Rust name {r}"));
        }
    }
    let live: Vec<usize> = (0..s.fields.len())
        .filter(|&i| s.fields[i].ty != Ty::Placeholder)
        .collect();
    let critical = s.fields.first().is_some_and(|f| {
        f.go_name == "Critical"
            && matches!(f.ty.underlying(), Ty::Slice(e) if matches!(e.underlying(), Ty::Uint { bits: 16, .. }))
    });

    // Default derives unless a field is a byte array longer than 32
    // (core implements Default for arrays only up to 32).
    let derive_default = live
        .iter()
        .all(|&i| !matches!(s.fields[i].ty.underlying(), Ty::ByteArray(n) if *n > 32));
    let _ = writeln!(o, "\n/// Go type `{name}`.");
    let _ = writeln!(
        o,
        "#[derive(Clone, Debug, PartialEq, Eq{})]",
        if derive_default { ", Default" } else { "" }
    );
    let _ = writeln!(o, "pub struct {name} {{");
    for &i in &live {
        let f = &s.fields[i];
        let _ = writeln!(o, "    /// `{}`", f.key);
        let _ = writeln!(o, "    pub {}: {},", rname[i], rust_ty(&f.ty));
    }
    let _ = writeln!(o, "}}");

    if !derive_default {
        let _ = writeln!(o, "\nimpl ::core::default::Default for {name} {{");
        let _ = writeln!(o, "    fn default() -> Self {{");
        let _ = writeln!(o, "        {name} {{");
        for &i in &live {
            let _ = writeln!(o, "            {}: {},", rname[i], default_expr(&s.fields[i].ty));
        }
        let _ = writeln!(o, "        }}\n    }}\n}}");
    }

    let n = s.fields.len();
    let _ = writeln!(o, "\nimpl {name} {{");
    let _ = writeln!(
        o,
        "    const GREENPACK_SCHEMA: ::greenpack::StructSchema = ::greenpack::StructSchema {{"
    );
    let _ = writeln!(o, "        name: {name:?},");
    let _ = write!(o, "        keys: &[");
    for f in &s.fields {
        let _ = write!(o, "{}, ", bytes_lit(f.key.as_bytes()));
    }
    let _ = writeln!(o, "],");
    let _ = write!(o, "        skip: &[");
    for f in &s.fields {
        let _ = write!(o, "{}, ", f.ty == Ty::Placeholder);
    }
    let _ = writeln!(o, "],");
    let _ = writeln!(o, "        has_zids: {},", s.has_zids);
    let _ = writeln!(o, "        num_zids: {},", s.num_zids);
    let _ = writeln!(o, "    }};");
    let _ = writeln!(o, "\n    /// The number of zids (one more than the highest).");
    let _ = writeln!(o, "    pub const NUM_ZIDS: usize = {};", s.num_zids);

    let _ = writeln!(o, "\n    /// Whether field `i` holds the value the writer omits.");
    let _ = writeln!(o, "    fn greenpack_empty(&self, i: usize) -> bool {{");
    let _ = writeln!(o, "        match i {{");
    for &i in &live {
        let f = &s.fields[i];
        let _ = writeln!(
            o,
            "            {i} => {},",
            empty_expr(f.ty.underlying(), &format!("self.{}", rname[i]))
        );
    }
    let _ = writeln!(o, "            _ => true,\n        }}\n    }}");

    let _ = writeln!(
        o,
        "\n    fn greenpack_read(&mut self, i: usize, r: &mut ::greenpack::Reader<'_>) -> ::core::result::Result<(), ::greenpack::Error> {{"
    );
    let _ = writeln!(o, "        match i {{");
    for &i in &live {
        let _ = writeln!(
            o,
            "            {i} => {{ {} }}",
            read_code(&s.fields[i].ty, &format!("self.{}", rname[i]))
        );
    }
    let _ = writeln!(o, "            _ => {{}}\n        }}\n        Ok(())\n    }}\n}}");

    let _ = writeln!(o, "\nimpl ::greenpack::Msg for {name} {{");
    let _ = writeln!(
        o,
        "    const SCHEMA: &'static ::greenpack::StructSchema = &Self::GREENPACK_SCHEMA;"
    );
    let _ = writeln!(o, "\n    fn encode(&self, out: &mut ::greenpack::Vec<u8>) {{");
    let _ = writeln!(
        o,
        "        let n = (0..{n}).filter(|&i| !self.greenpack_empty(i)).count();"
    );
    let _ = writeln!(o, "        ::greenpack::write_map_header(out, n as u32);");
    for &i in &live {
        let f = &s.fields[i];
        let _ = writeln!(o, "        if !self.greenpack_empty({i}) {{");
        let _ = writeln!(
            o,
            "            out.extend_from_slice({});",
            bytes_lit(&encoded_key(&f.key))
        );
        let _ = writeln!(
            o,
            "            {}",
            write_code(&f.ty, &format!("self.{}", rname[i]), false)
        );
        let _ = writeln!(o, "        }}");
    }
    let _ = writeln!(o, "    }}");
    let _ = writeln!(
        o,
        "\n    fn decode_into(&mut self, r: &mut ::greenpack::Reader<'_>) -> ::core::result::Result<(), ::greenpack::Error> {{"
    );
    let _ = writeln!(o, "        let mut d = r.begin_struct(Self::SCHEMA)?;");
    let _ = writeln!(o, "        loop {{");
    let _ = writeln!(o, "            match d.next(r)? {{");
    let _ = writeln!(o, "                ::greenpack::Step::Done => break,");
    let _ = writeln!(o, "                ::greenpack::Step::Field(i) => {{");
    let _ = writeln!(o, "                    self.greenpack_read(i, r)?;");
    let _ = writeln!(
        o,
        "                    d.check_present(r, self.greenpack_empty(i))?;"
    );
    let _ = writeln!(o, "                }}");
    let _ = writeln!(
        o,
        "                ::greenpack::Step::Missing(i) => self.greenpack_read(i, r)?,"
    );
    let _ = writeln!(o, "            }}\n        }}");
    if critical {
        let _ = writeln!(
            o,
            "        ::greenpack::check_critical(r, &self.{}, Self::NUM_ZIDS)?;",
            rname[0]
        );
    }
    let _ = writeln!(o, "        Ok(())\n    }}\n}}");
    if opts.random {
        let _ = writeln!(o, "\nimpl ::greenpack::random::Random for {name} {{");
        let _ = writeln!(
            o,
            "    fn random(rng: &mut ::greenpack::random::Rng, s: ::greenpack::random::Shape) -> Self {{"
        );
        let _ = writeln!(
            o,
            "        let s = ::greenpack::random::Shape {{ depth: s.depth + 1, full: s.full }};"
        );
        let _ = writeln!(o, "        {name} {{");
        for &i in &live {
            let e = if i == 0 && critical {
                "::greenpack::random::random_critical(rng, s, Self::NUM_ZIDS)".to_string()
            } else {
                random_expr(&s.fields[i].ty)
            };
            let _ = writeln!(o, "            {}: {e},", rname[i]);
        }
        let _ = writeln!(o, "        }}\n    }}\n}}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (go, rust) in [
            ("BankID", "bank_id"),
            ("SigSLH192s", "sig_slh192s"),
            ("EkMLKEM", "ek_mlkem"),
            ("PkFrodo", "pk_frodo"),
            ("TBS", "tbs"),
            ("NonceC", "nonce_c"),
            ("HTTPServer", "http_server"),
            ("Critical", "critical"),
            ("SigMLDSA87", "sig_mldsa87"),
        ] {
            assert_eq!(snake(go), rust, "{go}");
        }
        assert_eq!(screaming("KindClientHello"), "KIND_CLIENT_HELLO");
        assert_eq!(ident("type".into()), "r#type");
    }
}
