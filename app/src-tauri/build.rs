// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

fn main() {
    tauri_build::build();
    // Tauri links its Windows resource (with the common-controls v6 manifest)
    // into binaries only. Test and example executables need it too, or they fail to load
    // (STATUS_ENTRYPOINT_NOT_FOUND) because the dialog code imports
    // functions that only exist in comctl32 v6.
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
        for name in ["libresource.a", "resource.lib"] {
            let p = out.join(name);
            if p.exists() {
                println!("cargo:rustc-link-arg-tests={}", p.display());
                println!("cargo:rustc-link-arg-examples={}", p.display());
            }
        }
    }
}
