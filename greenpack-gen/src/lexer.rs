//! A lexer for the subset of Go that schema files use, with Go's
//! automatic semicolon insertion.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    /// An integer or rune literal's value; None if it does not fit.
    Int(Option<i128>),
    /// A float or imaginary literal (never valid in a schema position).
    Float,
    Str(String),
    Punct(&'static str),
    Semi,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

const PUNCTS: &[&str] = &[
    "<<=", ">>=", "&^=", "...", "&&", "||", "<-", "++", "--", "==", "!=", "<=", ">=", ":=", "+=", "-=", "*=",
    "/=", "%=", "&=", "|=", "^=", "<<", ">>", "&^", "+", "-", "*", "/", "%", "&", "|", "^", "<", ">", "=",
    "!", "~", "(", ")", "[", "]", "{", "}", ",", ";", ".", ":",
];

pub fn lex(src: &str) -> Result<Vec<Token>, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut line = 1;
    let mut out: Vec<Token> = Vec::new();
    // Go inserts a semicolon at a newline after these tokens.
    fn wants_semi(t: Option<&Token>) -> bool {
        match t.map(|t| &t.tok) {
            // Identifiers and break/continue/return/fallthrough; other
            // keywords never end a line in valid Go.
            Some(Tok::Ident(_)) => true,
            Some(Tok::Int(_)) | Some(Tok::Float) | Some(Tok::Str(_)) => true,
            Some(Tok::Punct(p)) => matches!(*p, ")" | "]" | "}" | "++" | "--"),
            _ => false,
        }
    }
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            if wants_semi(out.last()) {
                out.push(Token { tok: Tok::Semi, line });
            }
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if src[i..].starts_with("/*") {
            let end = src[i + 2..]
                .find("*/")
                .ok_or(format!("line {line}: unterminated comment"))?;
            let body = &src[i..i + 2 + end + 2];
            let nl = body.matches('\n').count();
            if nl > 0 && wants_semi(out.last()) {
                out.push(Token { tok: Tok::Semi, line });
            }
            line += nl;
            i += body.len();
            continue;
        }
        let start_line = line;
        let push = |out: &mut Vec<Token>, tok| {
            out.push(Token {
                tok,
                line: start_line,
            })
        };
        if c == b'_' || c.is_ascii_alphabetic() || c >= 0x80 {
            let s = i;
            while i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphanumeric() || b[i] >= 0x80) {
                i += 1;
            }
            push(&mut out, Tok::Ident(src[s..i].to_string()));
            continue;
        }
        if c.is_ascii_digit() || (c == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let s = i;
            let hex = src[i..].starts_with("0x") || src[i..].starts_with("0X");
            while i < b.len() {
                let d = b[i];
                let sign = (d == b'+' || d == b'-')
                    && if hex {
                        matches!(b[i - 1], b'p' | b'P')
                    } else {
                        matches!(b[i - 1], b'e' | b'E')
                    };
                if !(d.is_ascii_alphanumeric() || d == b'_' || d == b'.' || sign) {
                    break;
                }
                i += 1;
            }
            push(&mut out, parse_number(&src[s..i]));
            continue;
        }
        match c {
            b'`' => {
                let end = src[i + 1..]
                    .find('`')
                    .ok_or(format!("line {line}: unterminated raw string"))?;
                let body = &src[i + 1..i + 1 + end];
                line += body.matches('\n').count();
                push(&mut out, Tok::Str(body.replace('\r', "")));
                i += end + 2;
            }
            b'"' => {
                let (s, n) = unquote(&src[i..], b'"').ok_or(format!("line {line}: bad string literal"))?;
                push(&mut out, Tok::Str(s));
                i += n;
            }
            b'\'' => {
                let (s, n) = unquote(&src[i..], b'\'').ok_or(format!("line {line}: bad rune literal"))?;
                let mut cs = s.chars();
                let v = match (cs.next(), cs.next()) {
                    (Some(ch), None) => Some(ch as i128),
                    _ => return Err(format!("line {line}: bad rune literal")),
                };
                push(&mut out, Tok::Int(v));
                i += n;
            }
            _ => {
                let p = PUNCTS
                    .iter()
                    .find(|p| src[i..].starts_with(**p))
                    .ok_or(format!("line {line}: unexpected character {:?}", c as char))?;
                push(&mut out, if *p == ";" { Tok::Semi } else { Tok::Punct(p) });
                i += p.len();
            }
        }
    }
    if wants_semi(out.last()) {
        out.push(Token { tok: Tok::Semi, line });
    }
    out.push(Token { tok: Tok::Eof, line });
    Ok(out)
}

fn parse_number(s: &str) -> Tok {
    let t: String = s.chars().filter(|&c| c != '_').collect();
    let lower = t.to_ascii_lowercase();
    let (digits, radix) = if let Some(h) = lower.strip_prefix("0x") {
        if h.contains('p') || h.contains('.') {
            return Tok::Float;
        }
        (h.to_string(), 16)
    } else if let Some(o) = lower.strip_prefix("0o") {
        (o.to_string(), 8)
    } else if let Some(bin) = lower.strip_prefix("0b") {
        (bin.to_string(), 2)
    } else if lower.contains(['.', 'e', 'i']) {
        return Tok::Float;
    } else if lower.len() > 1 && lower.starts_with('0') {
        (lower[1..].to_string(), 8)
    } else {
        (lower, 10)
    };
    Tok::Int(i128::from_str_radix(&digits, radix).ok())
}

/// Decodes a Go interpreted string or rune literal at the start of `s`;
/// returns the value and the literal's length.
fn unquote(s: &str, q: u8) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 1;
    while i < b.len() {
        match b[i] {
            c if c == q => return Some((String::from_utf8(out).ok()?, i + 1)),
            b'\n' => return None,
            b'\\' => {
                let e = *b.get(i + 1)?;
                i += 2;
                let hex = |n: usize, i: usize| u32::from_str_radix(s.get(i..i + n)?, 16).ok();
                match e {
                    b'a' => out.push(7),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'v' => out.push(11),
                    b'\\' | b'\'' | b'"' => out.push(e),
                    b'x' => {
                        out.push(hex(2, i)? as u8);
                        i += 2;
                    }
                    b'0'..=b'7' => {
                        out.push(u8::from_str_radix(s.get(i - 1..i + 2)?, 8).ok()?);
                        i += 2;
                    }
                    b'u' | b'U' => {
                        let n = if e == b'u' { 4 } else { 8 };
                        let ch = char::from_u32(hex(n, i)?)?;
                        out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                        i += n;
                    }
                    _ => return None,
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn semicolons_and_literals() {
        let t = toks("type A struct {\n X [0x10]byte `zid:\"0\"` // c\n}\n");
        assert_eq!(t[4], Tok::Ident("X".into()));
        assert_eq!(t[6], Tok::Int(Some(16)));
        assert_eq!(t[9], Tok::Str("zid:\"0\"".into()));
        assert_eq!(t[10], Tok::Semi);
        assert_eq!(
            toks("1_000 0o17 017 0b11 'a' 1.5")[..6],
            [
                Tok::Int(Some(1000)),
                Tok::Int(Some(15)),
                Tok::Int(Some(15)),
                Tok::Int(Some(3)),
                Tok::Int(Some(97)),
                Tok::Float
            ]
        );
        assert_eq!(toks("\"a\\x41\\u00e9\"")[0], Tok::Str("aAé".into()));
    }
}
