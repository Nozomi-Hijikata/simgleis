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
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, data)?;
        writeln!(file)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[test]
fn failed_publish_removes_only_its_temporary_file() {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    let path = dir.join("occupied");
    fs::create_dir(&path).unwrap();
    assert!(write(&path, &"pending").is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(&dir).unwrap();
}
