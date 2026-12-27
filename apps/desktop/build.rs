fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

// Native Windows builds use the same artwork and Cargo version as the other
// platforms. Keep the generated .ico and version information in OUT_DIR.
#[cfg(windows)]
fn embed_windows_resources() {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
        imageops::FilterType,
    };
    use std::{env, fs, path::PathBuf};

    const ARTWORK: &str = "../../assets/appearance/forge.png";
    println!("cargo:rerun-if-changed={ARTWORK}");
    println!("cargo:rerun-if-changed=forge.rc.in");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let artwork = image::open(ARTWORK).expect("load FORGE icon");
    let frames = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].map(|size| {
        let pixels = artwork
            .resize_exact(size, size, FilterType::Lanczos3)
            .into_rgba8();
        IcoFrame::as_png(&pixels, size, size, ExtendedColorType::Rgba8).expect("encode icon frame")
    });
    IcoEncoder::new(fs::File::create(out.join("forge.ico")).unwrap())
        .encode_images(&frames)
        .expect("write FORGE icon");

    let version = env!("CARGO_PKG_VERSION");
    let numbers = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ",",
        env!("CARGO_PKG_VERSION_MINOR"),
        ",",
        env!("CARGO_PKG_VERSION_PATCH"),
        ",0"
    );
    let rc = out.join("forge.rc");
    let data = include_str!("forge.rc.in")
        .replace("@VERSION@", version)
        .replace("@NUMBERS@", numbers);
    fs::write(&rc, data).unwrap();
    embed_resource::compile_for(rc, ["forge"], embed_resource::ParamsIncludeDirs([out]))
        .manifest_required()
        .expect("embed Explorer icon and version information");
}
