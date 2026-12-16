//! The deprecated tag (msg:",deprecated" or deprecated:"true") changes
//! nothing, as in Go greenpack, where it is only schema metadata: a field
//! is retired by giving it the type struct{}.

use greenpack_gen::emit::Options;
use greenpack_gen::{generate_from_sources, generate_js_from_sources};

const PLAIN: &str = r#"package p
type S struct {
	Name string   `zid:"0"`
	GPA  struct{} `zid:"1"`
	Old  uint32   `zid:"2"`
	X    uint8    `zid:"3" msg:"x"`
}
"#;

const TAGGED: &str = r#"package p
type S struct {
	Name string   `zid:"0"`
	GPA  struct{} `zid:"1" msg:",deprecated"`
	Old  uint32   `zid:"2" deprecated:"true"`
	X    uint8    `zid:"3" msg:"x,omitempty,deprecated"`
}
"#;

#[test]
fn deprecated_changes_nothing() {
    let rs = |src| generate_from_sources(&[("s.go", src)], "s.go", Options::default()).unwrap();
    assert_eq!(rs(TAGGED), rs(PLAIN));
    let js = |src| generate_js_from_sources(&[("s.go", src)], "s.go", "greenpack-js").unwrap();
    assert_eq!(js(TAGGED), js(PLAIN));
    // The retired field is a placeholder; the deprecated uint32 is a field.
    let out = js(TAGGED);
    assert!(out.contains(r#"["GPA", "", t.skip]"#), "{out}");
    assert!(out.contains(r#"["Old", "Old_zid02_u32", t.u32]"#), "{out}");
}
