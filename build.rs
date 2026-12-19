fn main() {
    println!("cargo:rerun-if-changed=assets/rlink.ico");
    println!("cargo:rerun-if-changed=assets/rlink.rc");
    embed_resource::compile_for("assets/rlink.rc", ["rlink"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
