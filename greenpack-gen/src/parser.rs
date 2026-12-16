//! A parser for Go schema files: package, imports, type and const
//! declarations. `var` and `func` declarations are skipped.

use crate::lexer::{Tok, Token, lex};

#[derive(Clone, Debug)]
pub enum TypeExpr {
    Name(String),
    Qualified(String, String),
    Ptr(Box<TypeExpr>),
    Slice(Box<TypeExpr>),
    Array(Vec<Tok>, Box<TypeExpr>),
    Map(Box<TypeExpr>, Box<TypeExpr>),
    Struct(Vec<FieldDecl>),
    /// interface, func, chan, generic instantiation: never encodable here.
    Other(&'static str),
}

#[derive(Clone, Debug)]
pub struct FieldDecl {
    /// Empty for an embedded field.
    pub names: Vec<String>,
    pub ty: TypeExpr,
    pub tag: Option<String>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct TypeSpec {
    pub name: String,
    pub ty: TypeExpr,
    pub generic: bool,
    pub alias: bool,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct ConstSpec {
    pub name: String,
    /// The declared type, if any.
    pub ty: Option<TypeExpr>,
    /// The expression's tokens (repeated from the previous spec when
    /// omitted in a group), and the spec's iota.
    pub expr: Vec<Tok>,
    pub iota: i128,
}

#[derive(Clone, Debug, Default)]
pub struct File {
    pub package: String,
    /// (local name, import path)
    pub imports: Vec<(String, String)>,
    pub types: Vec<TypeSpec>,
    pub consts: Vec<ConstSpec>,
}

struct P {
    t: Vec<Token>,
    i: usize,
}

type R<T> = Result<T, String>;

impl P {
    fn peek(&self) -> &Tok {
        &self.t[self.i].tok
    }
    fn peek_at(&self, k: usize) -> &Tok {
        &self.t[(self.i + k).min(self.t.len() - 1)].tok
    }
    fn line(&self) -> usize {
        self.t[self.i].line
    }
    fn next(&mut self) -> Tok {
        let t = self.t[self.i].tok.clone();
        if self.i < self.t.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn err<T>(&self, msg: &str) -> R<T> {
        Err(format!("line {}: {} (at {:?})", self.line(), msg, self.peek()))
    }
    fn is_p(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == k)
    }
    fn expect_p(&mut self, p: &str) -> R<()> {
        if self.is_p(p) {
            self.next();
            Ok(())
        } else {
            self.err(&format!("expected {p:?}"))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.next() {
            Tok::Ident(s) => Ok(s),
            _ => {
                self.i -= 1;
                self.err("expected identifier")
            }
        }
    }
    fn skip_semis(&mut self) {
        while *self.peek() == Tok::Semi {
            self.next();
        }
    }
    fn end_spec(&mut self) -> R<()> {
        match self.peek() {
            Tok::Semi => {
                self.next();
                Ok(())
            }
            Tok::Punct(")") | Tok::Punct("}") | Tok::Eof => Ok(()),
            _ => self.err("expected end of declaration"),
        }
    }

    /// Skips a balanced group starting at the current opening bracket.
    fn skip_group(&mut self) -> R<()> {
        let mut depth = 0i32;
        loop {
            match self.next() {
                Tok::Punct("(") | Tok::Punct("[") | Tok::Punct("{") => depth += 1,
                Tok::Punct(")") | Tok::Punct("]") | Tok::Punct("}") => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                Tok::Eof => return self.err("unbalanced brackets"),
                _ => {}
            }
        }
    }

    /// Skips to the end of the current declaration: the next semicolon
    /// outside brackets.
    fn skip_decl(&mut self) -> R<()> {
        loop {
            match self.peek() {
                Tok::Semi => {
                    self.next();
                    return Ok(());
                }
                Tok::Eof => return Ok(()),
                Tok::Punct("(") | Tok::Punct("[") | Tok::Punct("{") => self.skip_group()?,
                _ => {
                    self.next();
                }
            }
        }
    }

    fn file(&mut self) -> R<File> {
        let mut f = File::default();
        self.skip_semis();
        if !self.is_kw("package") {
            return self.err("expected package clause");
        }
        self.next();
        f.package = self.ident()?;
        loop {
            self.skip_semis();
            match self.peek().clone() {
                Tok::Eof => return Ok(f),
                Tok::Ident(k) if k == "import" => {
                    self.next();
                    self.group(|p| {
                        let name = if let Tok::Ident(n) = p.peek().clone() {
                            p.next();
                            Some(n)
                        } else if p.is_p(".") {
                            p.next();
                            Some(".".into())
                        } else {
                            None
                        };
                        let Tok::Str(path) = p.next() else {
                            return p.err("expected import path");
                        };
                        let local = name.unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").to_string());
                        f.imports.push((local, path));
                        p.end_spec()
                    })?;
                }
                Tok::Ident(k) if k == "type" => {
                    self.next();
                    self.group(|p| {
                        let ts = p.type_spec()?;
                        f.types.push(ts);
                        p.end_spec()
                    })?;
                }
                Tok::Ident(k) if k == "const" => {
                    self.next();
                    let mut iota = 0;
                    let mut prev: (Option<TypeExpr>, Vec<Vec<Tok>>) = (None, Vec::new());
                    self.group(|p| {
                        p.const_spec(&mut f.consts, iota, &mut prev)?;
                        iota += 1;
                        p.end_spec()
                    })?;
                }
                Tok::Ident(k) if k == "var" => {
                    self.next();
                    self.skip_decl()?;
                }
                Tok::Ident(k) if k == "func" => {
                    self.next();
                    self.skip_func()?;
                }
                _ => return self.err("expected declaration"),
            }
        }
    }

    /// A declaration that is either one spec or a parenthesized group.
    fn group(&mut self, mut spec: impl FnMut(&mut Self) -> R<()>) -> R<()> {
        if self.is_p("(") {
            self.next();
            loop {
                self.skip_semis();
                if self.is_p(")") {
                    self.next();
                    return Ok(());
                }
                spec(self)?;
            }
        }
        spec(self)
    }

    fn skip_func(&mut self) -> R<()> {
        // Receiver, name, type parameters, parameters, results: skip until
        // the body's brace (or the end of a body-less declaration). Braces
        // of struct{...} or interface{...} types in the signature are
        // skipped as groups.
        loop {
            match self.peek() {
                Tok::Semi | Tok::Eof => return self.skip_decl(),
                Tok::Ident(k) if k == "struct" || k == "interface" => {
                    self.next();
                    if self.is_p("{") {
                        self.skip_group()?;
                    }
                }
                Tok::Punct("(") | Tok::Punct("[") => self.skip_group()?,
                Tok::Punct("{") => {
                    self.skip_group()?;
                    return self.end_spec();
                }
                _ => {
                    self.next();
                }
            }
        }
    }

    fn type_spec(&mut self) -> R<TypeSpec> {
        let line = self.line();
        let name = self.ident()?;
        let mut generic = false;
        // `type X[T any] ...` versus `type X [N]T`: type parameters start
        // with an identifier that is not followed by `]`.
        if self.is_p("[")
            && matches!(self.peek_at(1), Tok::Ident(_))
            && !matches!(self.peek_at(2), Tok::Punct("]"))
        {
            self.skip_group()?;
            generic = true;
        }
        let alias = self.is_p("=");
        if alias {
            self.next();
        }
        let ty = self.ty()?;
        Ok(TypeSpec {
            name,
            ty,
            generic,
            alias,
            line,
        })
    }

    fn starts_type(&self) -> bool {
        match self.peek() {
            Tok::Ident(_) => true,
            Tok::Punct(p) => matches!(*p, "*" | "[" | "(" | "<-"),
            _ => false,
        }
    }

    fn ty(&mut self) -> R<TypeExpr> {
        match self.peek().clone() {
            Tok::Ident(k) if k == "struct" => {
                self.next();
                self.expect_p("{")?;
                let mut fields = Vec::new();
                loop {
                    self.skip_semis();
                    if self.is_p("}") {
                        self.next();
                        return Ok(TypeExpr::Struct(fields));
                    }
                    fields.push(self.field()?);
                }
            }
            Tok::Ident(k) if k == "map" => {
                self.next();
                self.expect_p("[")?;
                let key = self.ty()?;
                self.expect_p("]")?;
                Ok(TypeExpr::Map(Box::new(key), Box::new(self.ty()?)))
            }
            Tok::Ident(k) if k == "interface" => {
                self.next();
                self.skip_group()?;
                Ok(TypeExpr::Other("interface"))
            }
            Tok::Ident(k) if k == "func" => {
                self.next();
                self.skip_group()?; // parameters
                if self.is_p("(") {
                    self.skip_group()?;
                } else if self.starts_type() {
                    self.ty()?;
                }
                Ok(TypeExpr::Other("func"))
            }
            Tok::Ident(k) if k == "chan" => {
                self.next();
                if self.is_p("<-") {
                    self.next();
                }
                self.ty()?;
                Ok(TypeExpr::Other("chan"))
            }
            Tok::Punct("<-") => {
                self.next();
                self.ty().map(|_| TypeExpr::Other("chan"))
            }
            Tok::Ident(name) => {
                self.next();
                let t = if self.is_p(".") {
                    self.next();
                    TypeExpr::Qualified(name, self.ident()?)
                } else {
                    TypeExpr::Name(name)
                };
                if self.is_p("[") {
                    self.skip_group()?;
                    return Ok(TypeExpr::Other("generic instantiation"));
                }
                Ok(t)
            }
            Tok::Punct("*") => {
                self.next();
                Ok(TypeExpr::Ptr(Box::new(self.ty()?)))
            }
            Tok::Punct("(") => {
                self.next();
                let t = self.ty()?;
                self.expect_p(")")?;
                Ok(t)
            }
            Tok::Punct("[") => {
                self.next();
                if self.is_p("]") {
                    self.next();
                    return Ok(TypeExpr::Slice(Box::new(self.ty()?)));
                }
                let mut len = Vec::new();
                let mut depth = 0;
                loop {
                    match self.next() {
                        Tok::Punct("]") if depth == 0 => break,
                        Tok::Eof => return self.err("unterminated array length"),
                        t => {
                            if matches!(t, Tok::Punct("(") | Tok::Punct("[")) {
                                depth += 1;
                            }
                            if matches!(t, Tok::Punct(")") | Tok::Punct("]")) {
                                depth -= 1;
                            }
                            len.push(t);
                        }
                    }
                }
                Ok(TypeExpr::Array(len, Box::new(self.ty()?)))
            }
            _ => self.err("expected type"),
        }
    }

    fn field(&mut self) -> R<FieldDecl> {
        let line = self.line();
        let embedded = matches!(
            (self.peek(), self.peek_at(1)),
            (Tok::Punct("*"), _)
                | (
                    Tok::Ident(_),
                    Tok::Punct(".") | Tok::Semi | Tok::Str(_) | Tok::Punct("}")
                )
        );
        let mut names = Vec::new();
        if !embedded {
            names.push(self.ident()?);
            while self.is_p(",") {
                self.next();
                names.push(self.ident()?);
            }
        }
        let ty = self.ty()?;
        let tag = if let Tok::Str(s) = self.peek().clone() {
            self.next();
            Some(s)
        } else {
            None
        };
        if !self.is_p("}") {
            if *self.peek() != Tok::Semi {
                return self.err("expected end of field");
            }
            self.next();
        }
        Ok(FieldDecl { names, ty, tag, line })
    }

    fn const_spec(
        &mut self,
        out: &mut Vec<ConstSpec>,
        iota: i128,
        prev: &mut (Option<TypeExpr>, Vec<Vec<Tok>>),
    ) -> R<()> {
        let mut names = vec![self.ident()?];
        while self.is_p(",") {
            self.next();
            names.push(self.ident()?);
        }
        let mut ty = None;
        if !self.is_p("=") && *self.peek() != Tok::Semi && !self.is_p(")") {
            ty = Some(self.ty()?);
        }
        if self.is_p("=") {
            self.next();
            let mut exprs = vec![Vec::new()];
            let mut depth = 0;
            loop {
                match self.peek() {
                    Tok::Semi | Tok::Eof => break,
                    Tok::Punct(")") if depth == 0 => break,
                    Tok::Punct(",") if depth == 0 => {
                        self.next();
                        exprs.push(Vec::new());
                        continue;
                    }
                    Tok::Punct("(") | Tok::Punct("[") | Tok::Punct("{") => depth += 1,
                    Tok::Punct(")") | Tok::Punct("]") | Tok::Punct("}") => depth -= 1,
                    _ => {}
                }
                let t = self.next();
                exprs.last_mut().unwrap().push(t);
            }
            *prev = (ty.clone(), exprs);
        } else {
            ty = prev.0.clone();
        }
        for (k, name) in names.into_iter().enumerate() {
            let expr = prev.1.get(k).cloned().unwrap_or_default();
            out.push(ConstSpec {
                name,
                ty: ty.clone(),
                expr,
                iota,
            });
        }
        Ok(())
    }
}

pub fn parse(src: &str) -> R<File> {
    let t = lex(src)?;
    P { t, i: 0 }.file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_schema_shapes() {
        let f = parse(
            r#"package p

import (
	"time"
	g "github.com/x/y"
)

const (
	A uint8 = 0x20
	B
	C = iota * 2
	Big = 1 << 10
)

type Kind uint8
type G[T any] struct{ X T }
type S struct {
	X, Y   uint8           `zid:"0"`
	At     time.Time       `zid:"1"`
	F      [Big]byte       `zid:"2"`
	M      map[string]int
	Fn     func(int) error
	E      struct{}        `zid:"3"`
	*Emb
	g.Thing
}

func (s *S) M() map[string]interface{} { return nil }
var v = struct{ a int }{1}
"#,
        )
        .unwrap();
        assert_eq!(f.package, "p");
        assert_eq!(f.imports[1], ("g".into(), "github.com/x/y".into()));
        assert_eq!(f.consts.len(), 4);
        assert_eq!(f.consts[1].expr, vec![Tok::Int(Some(0x20))]);
        assert_eq!(f.consts[2].iota, 2);
        assert_eq!(f.types.len(), 3);
        assert!(f.types[1].generic);
        let TypeExpr::Struct(fields) = &f.types[2].ty else {
            panic!()
        };
        assert_eq!(fields.len(), 8);
        assert_eq!(fields[0].names, vec!["X", "Y"]);
        assert_eq!(fields[0].tag.as_deref(), Some("zid:\"0\""));
        assert!(fields[6].names.is_empty() && fields[7].names.is_empty());
    }
}
