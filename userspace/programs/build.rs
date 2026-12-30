fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo::rustc-link-arg-bins=-T{dir}/../../sdk/program.ld");
    println!("cargo::rerun-if-changed=../../sdk/program.ld");
}
