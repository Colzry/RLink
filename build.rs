fn main() {
    println!("cargo:rerun-if-changed=assets/empty.svg");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let tree =
        resvg::usvg::Tree::from_data(include_bytes!("assets/empty.svg"), &Default::default())
            .unwrap();
    let size = tree.size().to_int_size();
    let mut pixels = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(&tree, Default::default(), &mut pixels.as_mut());
    pixels.save_png(out.join("empty.png")).unwrap();
    let ico = include_bytes!("assets/rlink.ico");
    let last = 6 + (u16::from_le_bytes([ico[4], ico[5]]) as usize - 1) * 16;
    let offset = u32::from_le_bytes(ico[last + 12..last + 16].try_into().unwrap()) as usize;
    std::fs::write(out.join("icon.png"), &ico[offset..]).unwrap();
    println!("cargo:rerun-if-changed=assets/rlink.ico");
    println!("cargo:rerun-if-changed=assets/rlink.rc");
    embed_resource::compile_for("assets/rlink.rc", ["rlink"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
    println!("cargo:rustc-check-cfg=cfg(embedded_msi)");
    println!("cargo:rerun-if-changed=assets/setup.rc");
    embed_resource::compile_for("assets/setup.rc", ["setup"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
    println!("cargo:rerun-if-changed=assets/uninstall.rc");
    embed_resource::compile_for("assets/uninstall.rc", ["uninstall"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
