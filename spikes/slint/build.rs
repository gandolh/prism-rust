use slint_build::{CompileError, CompilerConfiguration, EmbedResourcesKind, compile_with_config};

fn main() -> Result<(), CompileError> {
    let config = CompilerConfiguration::new()
        .with_style("fluent-dark".to_owned())
        .embed_resources(EmbedResourcesKind::EmbedFiles);
    compile_with_config("ui/main.slint", config)
}
