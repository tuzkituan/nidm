fn main() {
    // The Slint UI is used everywhere but Linux, which gets GTK.
    #[cfg(not(target_os = "linux"))]
    {
        let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
        slint_build::compile_with_config("ui/main.slint", config).unwrap();
    }
}
