//! Bundle workspace symbols in the executable so that packaged and development builds match.
use std::{env, fmt::Write as _, fs, path::PathBuf};

fn main() -> std::io::Result<()> {
	println!("cargo:rustc-link-arg=-Wl,-ObjC");

	let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/workspace-symbols");

	println!("cargo:rerun-if-changed={}", dir.display());

	let mut symbols = String::new();

	for (sub, lookup) in [("", "symbol"), ("light", "light_symbol")] {
		writeln!(symbols, "fn {lookup}(key:&str)->Option<&'static [u8]> {{match key {{")
			.expect("start symbol lookup");

		let mut files = fs::read_dir(dir.join(sub))?.collect::<Result<Vec<_>, _>>()?;

		files.sort_by_key(|f| f.file_name());

		for file in files {
			let p = file.path();

			if !p.extension().is_some_and(|s| s == "png") {
				continue;
			}

			let name = p.file_stem().expect("symbol name");

			writeln!(symbols, "{name:?}=>Some(include_bytes!({p:?})),").expect("write symbol");
		}

		symbols.push_str("_=>None}}\n");
	}

	fs::write(
		PathBuf::from(env::var_os("OUT_DIR").expect("cargo output path")).join("symbols.rs"),
		symbols,
	)
}
