use slint_build::{CompileError, CompilerConfiguration, EmbedResourcesKind, compile_with_config};

fn main() -> Result<(), CompileError> {
    // Names the elements, so that tests can find them. Nothing a release needs.
    let debug = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    let config = CompilerConfiguration::new()
        .with_style("fluent-dark".to_owned())
        .with_debug_info(debug)
        .embed_resources(EmbedResourcesKind::EmbedFiles);
    compile_with_config("ui/main.slint", config)
}
