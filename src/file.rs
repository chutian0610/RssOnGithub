use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result};
use tempfile::Builder;

pub(crate) fn write_file(path: &Path, contents: &[u8], mode: u32) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut builder = Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (&mut builder, mode);
    let mut file = builder.tempfile_in(parent)?;
    file.write_all(contents)?;
    file.persist(path)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}
