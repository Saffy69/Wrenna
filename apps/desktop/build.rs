fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

// Windows builds use the same artwork and Cargo version as the other
// platforms. Keep the generated .ico and version information in OUT_DIR.
fn embed_windows_resources() {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
        imageops::FilterType,
    };
    use std::{env, fs, path::PathBuf};

    const ARTWORK: &str = "../../assets/appearance/wrenna.png";
    const SIERRA: &str = "../../examples/Sierra/assets/alpine.webp";
    println!("cargo:rerun-if-changed={ARTWORK}");
    println!("cargo:rerun-if-changed={SIERRA}");
    println!("cargo:rerun-if-changed=wrenna.rc.in");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let artwork = image::open(ARTWORK).expect("load Wrenna icon");
    let frames = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].map(|size| {
        let pixels = artwork
            .resize_exact(size, size, FilterType::Lanczos3)
            .into_rgba8();
        IcoFrame::as_png(&pixels, size, size, ExtendedColorType::Rgba8).expect("encode icon frame")
    });
    IcoEncoder::new(fs::File::create(out.join("wrenna.ico")).unwrap())
        .encode_images(&frames)
        .expect("write Wrenna icon");

    // The NSIS welcome and finish panel is 164 × 314 at 100% scaling.
    // Composite the original app icon over Sierra at twice that resolution.
    let mut panel = image::open(SIERRA)
        .expect("load Sierra illustration")
        .resize_to_fill(328, 628, FilterType::Lanczos3)
        .to_rgba8();
    let mark = artwork.resize_exact(160, 160, FilterType::Lanczos3);
    image::imageops::overlay(&mut panel, &mark, 84, 234);
    image::DynamicImage::from(panel)
        .into_rgb8()
        .save(out.join("wrenna-setup.bmp"))
        .expect("write Wrenna setup artwork");

    let version = env!("CARGO_PKG_VERSION");
    let numbers = concat!(
        env!("CARGO_PKG_VERSION_MAJOR"),
        ",",
        env!("CARGO_PKG_VERSION_MINOR"),
        ",",
        env!("CARGO_PKG_VERSION_PATCH"),
        ",0"
    );
    let rc = out.join("wrenna.rc");
    let data = include_str!("wrenna.rc.in")
        .replace("@VERSION@", version)
        .replace("@NUMBERS@", numbers);
    fs::write(&rc, data).unwrap();
    embed_resource::compile_for(rc, ["wrenna"], embed_resource::ParamsIncludeDirs([out]))
        .manifest_required()
        .expect("embed Explorer icon and version information");
}
