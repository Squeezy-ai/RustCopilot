use std::env;
use std::path::PathBuf;

fn main() {
    tauri_build::build();

    let protoc = protoc_bin_vendored::protoc_bin_path().unwrap();
    env::set_var("PROTOC", protoc.as_os_str());

    let root: PathBuf = env::var("CARGO_MANIFEST_DIR").unwrap().into();
    prost_build::Config::new()
        .compile_protos(&[root.join("rustplus.proto")], &[root])
        .unwrap();
}
