fn main() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");

    cc::Build::new()
        .include(&src_dir)
        .file(src_dir.join("parser.c"))
        .compile("tree-sitter-blood-parser");

    cc::Build::new()
        .include(&src_dir)
        .file(src_dir.join("scanner.c"))
        .compile("tree-sitter-blood-scanner");

    println!("cargo:rerun-if-changed=src/parser.c");
    println!("cargo:rerun-if-changed=src/scanner.c");
}
