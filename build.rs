fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-env-changed=QUADRO_REPO");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Значок, манифест и сведения о версии для .exe. Номер берём из Cargo.toml.
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let res = format!("{}/res", std::env::var("CARGO_MANIFEST_DIR").unwrap()).replace('\\', "/");
    let rc = std::fs::read_to_string("res/quadro.rc.in").unwrap().replace("@NUM@", &format!("{},0", ver.replace('.', ","))).replace("@VER@", &ver).replace("@RES@", &res);
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("quadro.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
