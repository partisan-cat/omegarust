// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts the icon and the version in the program for Windows. (That it knows high-resolution screens, the toolkit's own
//! manifest says.)

use std::{env, error::Error, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=data/icon.ico");
    println!("cargo::rerun-if-env-changed=OMEGAQ_NAME");
    println!("cargo::rerun-if-env-changed=OMEGAQ_ICON");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let version = env::var("CARGO_PKG_VERSION")?;
    let numbers = version
        .split('-')
        .next()
        .unwrap_or_default()
        .replace('.', ",");
    // `omegaq-pack` says them when it makes a customer's packages
    let name = env::var("OMEGAQ_NAME").unwrap_or_else(|_| "OmegaQ Editor".into());
    let icon = match env::var_os("OMEGAQ_ICON") {
        Some(own) => own.into(),
        None => Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("data/icon.ico"),
    };
    println!("cargo::rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "/");
    let value = |key: &str, value: &str| format!("      VALUE \"{key}\", \"{value}\\0\"\n");
    let values = [
        value("FileDescription", &name),
        value("ProductName", &name),
        value("OriginalFilename", &format!("{name}.exe")),
        value("LegalCopyright", "GPL-3.0-or-later"),
        value("FileVersion", &version),
        value("ProductVersion", &version),
    ]
    .concat();
    let text = format!(
        "#pragma code_page(65001)\n1 ICON \"{icon}\"\n\
         1 VERSIONINFO\nFILEVERSION {numbers},0\nPRODUCTVERSION {numbers},0\nFILEOS 0x40004\nFILETYPE 1\nBEGIN\n  \
         BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904b0\"\n    BEGIN\n{values}    END\n  END\n  \
         BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
    );
    let file = Path::new(&env::var("OUT_DIR")?).join("about.rc");
    fs::write(&file, text)?;
    // the program works without them
    if let Err(e) = embed_resource::compile(file, embed_resource::NONE).manifest_optional() {
        println!("cargo::warning=The icon and the version are not in the program: {e}");
    }
    Ok(())
}
