fn main() {
    for path in ["assets/knob.rc", "assets/knob.ico", "assets/knob.manifest"] {
        println!("cargo:rerun-if-changed={path}");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/knob.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compile the Knob Windows resources");
    }
}
