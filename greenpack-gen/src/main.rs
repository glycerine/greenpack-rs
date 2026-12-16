//! greenpack-rs: generate Rust greenpack code from a Go schema.
//!
//!     greenpack-rs -file schema.go [-o out.rs] [-random]
//!
//! With no -o, the code goes to standard output. -random also implements
//! greenpack::random::Random (runtime feature `random`) for property tests.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut file: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut opts = greenpack_gen::emit::Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.trim_start_matches('-') {
            "file" => file = args.next().map(PathBuf::from),
            "o" => out = args.next().map(PathBuf::from),
            "random" => opts.random = true,
            "h" | "help" => {
                println!("usage: greenpack-rs -file <schema.go | dir> [-o out.rs] [-random]");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("greenpack-rs: unknown argument {a:?}; try -help");
                return ExitCode::from(2);
            }
        }
    }
    let Some(file) = file.or_else(|| std::env::var_os("GOFILE").map(PathBuf::from)) else {
        eprintln!("greenpack-rs: -file is required");
        return ExitCode::from(2);
    };
    let code = match greenpack_gen::generate(&file, opts) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("greenpack-rs: {e}");
            return ExitCode::FAILURE;
        }
    };
    match out {
        Some(o) => {
            if let Err(e) = std::fs::write(&o, code) {
                eprintln!("greenpack-rs: {}: {e}", o.display());
                return ExitCode::FAILURE;
            }
        }
        None => print!("{code}"),
    }
    ExitCode::SUCCESS
}
