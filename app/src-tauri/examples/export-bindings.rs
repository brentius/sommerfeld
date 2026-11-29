// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Regenerate `app/src/bindings/index.ts` from the Rust command and event types:
//! `cargo run --example export-bindings` (an example, so it is never bundled).

fn main() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/index.ts");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("bindings dir");
    sommerfeld_app::export_bindings(&path).expect("export bindings");
    println!("wrote {}", path.display());
}
