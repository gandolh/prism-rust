use std::env::var;
use std::error::Error;

use slint_build::{CompilerConfiguration, EmbedResourcesKind, compile_with_config};

fn main() -> Result<(), Box<dyn Error>> {
    // Names the elements, so that tests can find them. Nothing a release needs.
    let debug = var("PROFILE").is_ok_and(|profile| profile == "debug");
    let config = CompilerConfiguration::new()
        .with_style("fluent-dark".to_owned())
        .with_debug_info(debug)
        .embed_resources(EmbedResourcesKind::EmbedFiles);
    compile_with_config("ui/main.slint", config)?;
    if var("CARGO_CFG_WINDOWS").is_ok() {
        add_windows_resources()?;
    }
    Ok(())
}

/// The icon, the manifest, and the version that the file's Properties show.
fn add_windows_resources() -> Result<(), Box<dyn Error>> {
    for file in ["windows", "assets/prism-rust.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let number = |part: &str| var(format!("CARGO_PKG_VERSION_{part}"));
    let numbers = [number("MAJOR")?, number("MINOR")?, number("PATCH")?].join(",");
    let macros = [
        format!("VERSION={}", var("CARGO_PKG_VERSION")?),
        format!("VERSION_NUMBERS={numbers},0"),
    ];
    let compiled = embed_resource::compile("windows/prism-rust.rc", macros);
    // An error prints as its `Debug`, which has the compiler's own words.
    compiled
        .manifest_required()
        .map_err(|err| err.to_string())?;
    Ok(())
}
