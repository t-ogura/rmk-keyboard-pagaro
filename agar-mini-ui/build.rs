fn main() {
    // Fonts and images are converted at build time and placed in flash;
    // nothing is decoded on the microcontroller.
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer);
    slint_build::compile_with_config("ui/main.slint", config).expect("ui/main.slint failed to compile");
}
