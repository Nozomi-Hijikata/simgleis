use anyhow::Result;
use serde::Serialize;
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
use uuid::Uuid;
pub fn write(path: &Path, data: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut file = File::create_new(&tmp)?;
    serde_json::to_writer_pretty(&mut file, data)?;
    writeln!(file)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}
