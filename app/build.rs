//! The resources' folder watched (KompozR's resources are compiled in).

fn main() {
    println!("cargo:rerun-if-changed=kompozResources");
}
