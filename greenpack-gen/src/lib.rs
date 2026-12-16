//! Generates Rust greenpack code from Go schema files, with no Go
//! toolchain: the Go is parsed here, and keys, clues and zid rules follow
//! Go greenpack v0.544.0.

pub mod emit;
pub mod emit_js;
pub mod lexer;
pub mod model;
pub mod parser;

use std::path::Path;

/// Generates Rust from Go sources: (file name, source text) pairs, all of
/// one package. `label` names the input in the generated header.
pub fn generate_from_sources(
    sources: &[(&str, &str)],
    label: &str,
    opts: emit::Options,
) -> Result<String, String> {
    emit::emit(&schema_from_sources(sources)?, label, opts)
}

/// Generates JavaScript for greenpack-js from Go sources, importing the
/// runtime from `import` (usually "greenpack-js").
pub fn generate_js_from_sources(
    sources: &[(&str, &str)],
    label: &str,
    import: &str,
) -> Result<String, String> {
    Ok(emit_js::emit(&schema_from_sources(sources)?, label, import))
}

fn schema_from_sources(sources: &[(&str, &str)]) -> Result<model::Schema, String> {
    let mut files = Vec::new();
    for (name, src) in sources {
        files.push(parser::parse(src).map_err(|e| format!("{name}: {e}"))?);
    }
    model::build(&files)
}

/// Generates Rust from a Go file, or from every non-test, non-generated
/// `.go` file of a directory.
pub fn generate(path: &Path, opts: emit::Options) -> Result<String, String> {
    let (texts, label) = read_sources(path)?;
    let refs: Vec<(&str, &str)> = texts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    generate_from_sources(&refs, &label, opts)
}

/// Generates JavaScript as [`generate`] generates Rust.
pub fn generate_js(path: &Path, import: &str) -> Result<String, String> {
    let (texts, label) = read_sources(path)?;
    let refs: Vec<(&str, &str)> = texts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    generate_js_from_sources(&refs, &label, import)
}

/// The sources of a file or directory, and the label naming them.
fn read_sources(path: &Path) -> Result<(Vec<(String, String)>, String), String> {
    let mut names = Vec::new();
    if path.is_dir() {
        for e in std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if n.ends_with(".go") && !n.ends_with("_test.go") && !n.ends_with("_gen.go") {
                names.push(p);
            }
        }
        names.sort();
    } else {
        names.push(path.to_path_buf());
    }
    let mut texts = Vec::new();
    for p in &names {
        texts.push((
            p.display().to_string(),
            std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        ));
    }
    let label = path.file_name().and_then(|n| n.to_str()).unwrap_or("schema");
    Ok((texts, label.to_string()))
}
