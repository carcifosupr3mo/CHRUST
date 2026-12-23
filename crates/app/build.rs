fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=CHRUST_TEST_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // le DLL di Windows si cercano solo in System32: Chrust-Setup.exe parte da Download, dove
    // un file omonimo verrebbe caricato al loro posto
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    if let Err(e) = resources() {
        eprintln!("risorse Windows: {e}");
        std::process::exit(1);
    }
}

/// Icona, manifesto e versione del programma (quella di Cargo.toml) nelle proprieta' del file.
fn resources() -> Result<(), Box<dyn std::error::Error>> {
    let mut version = std::env::var("CARGO_PKG_VERSION")?;
    if std::env::var_os("CARGO_FEATURE_UPDATE_TEST").is_some()
        && let Ok(v) = std::env::var("CHRUST_TEST_VERSION")
    {
        version = v;
    }
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let number = format!("{},{},{},{}", next(), next(), next(), next());
    let dir = std::env::var("CARGO_MANIFEST_DIR")?.replace('\\', "/") + "/assets";
    let text = std::fs::read_to_string("assets/chrust.rc")?
        .replace("@DIR@", &dir)
        .replace("@NUM@", &number)
        .replace("@VERSION@", &version);
    let rc = std::path::Path::new(&std::env::var("OUT_DIR")?).join("chrust.rc");
    std::fs::write(&rc, text)?;
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required()?;
    Ok(())
}
