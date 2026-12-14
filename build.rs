#[cfg(not(feature = "dashboard"))]
fn main() {}
#[cfg(feature = "dashboard")]
use flate2::{Compression, write::GzEncoder};
#[cfg(feature = "dashboard")]
use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write},
    path::PathBuf,
};

#[cfg(feature = "dashboard")]
fn main() -> io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in [
        "favicon.svg",
        "dashboard.js",
        "dashboard.css",
        "licenses.md",
    ] {
        let path = format!("src/dashboard/dist/{name}");
        println!("cargo:rerun-if-changed={path}");
        let mut bytes = fs::read(path)?;
        if name == "licenses.md" {
            let license = "src/dashboard/tailwind.LICENSE";
            println!("cargo:rerun-if-changed={license}");
            bytes.extend_from_slice(b"\n\n## Tailwind CSS\n\n");
            bytes.extend(fs::read(license)?);
        }
        let mut hash = DefaultHasher::new();
        bytes.hash(&mut hash);
        fs::write(
            out.join(format!("{name}.etag")),
            format!(r#"W/"{:016x}""#, hash.finish()),
        )?;
        let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
        gzip.write_all(&bytes)?;
        fs::write(out.join(format!("{name}.gz")), gzip.finish()?)?;
    }
    Ok(())
}
