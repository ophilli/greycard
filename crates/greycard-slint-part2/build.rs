fn main() {
    let from = std::path::PathBuf::from(
        std::env::var_os("DEP_GREYCARD_SLINT_BASE_DIR").expect("the split UI"),
    );
    let to = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let name = "split-part2.rs";
    println!("cargo::rerun-if-changed={}", from.join(name).display());
    std::fs::copy(from.join(name), to.join(name)).expect("this crate's piece of the UI");
}
