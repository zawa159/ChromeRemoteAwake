fn main() {
    for path in [
        "assets/icons.rc",
        "assets/icons/connected.ico",
        "assets/icons/idle.ico",
        "assets/icons/unknown.ico",
        "assets/icons/LICENSE.txt",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }

    embed_resource::compile_for(
        "assets/icons.rc",
        ["chrome-remote-awake"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("compile and embed the Windows icon and license resources");
}
