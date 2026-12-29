fn main() {
    // include_dir embeds a directory. Rebuild for additions and removals as well as edits.
    println!("cargo:rerun-if-changed=../../clients/web");
    println!("cargo:rerun-if-changed=../../protocol/capabilities.json");
    println!("cargo:rerun-if-changed=../../package.json");
}
