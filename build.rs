use std::env;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protoc = protoc_bin_vendored::protoc_bin_path()?;
    env::set_var("PROTOC", protoc.as_os_str());

    let root: PathBuf = env::var("CARGO_MANIFEST_DIR")?.into();
    let proto = root.join("rustplus.proto");

    prost_build::Config::new().compile_protos(&[proto], &[root])?;
    Ok(())
}
