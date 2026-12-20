fn main() {
    println!("cargo:rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && let Err(e) =
            embed_resource::compile("assets/chrust.rc", embed_resource::NONE).manifest_required()
    {
        eprintln!("risorse Windows: {e}");
        std::process::exit(1);
    }
}
