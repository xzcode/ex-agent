use std::{
    fs,
    path::{Path, PathBuf},
};

/// Storage is private application data, never an arbitrary tool-controlled path.
/// Existing directories are checked rather than silently chmod-ed.
pub(crate) fn prepare(path: &Path) -> Result<PathBuf, &'static str> {
    if path.file_name().is_none() || path.as_os_str().is_empty() {
        return Err("database path must name a regular file");
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| "cannot resolve database directory")?
            .join(path)
    };
    let parent = absolute.parent().ok_or("database directory is missing")?;
    if !parent.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(parent)
            .map_err(|_| "cannot create private database directory")?;
    }
    let parent_info =
        fs::symlink_metadata(parent).map_err(|_| "cannot inspect database directory")?;
    if !parent_info.is_dir() || parent_info.file_type().is_symlink() {
        return Err("database directory must be a real directory");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if parent_info.permissions().mode() & 0o077 != 0 {
            return Err("database directory must be private (mode 0700)");
        }
    }
    let absolute = parent
        .canonicalize()
        .map_err(|_| "cannot resolve database directory")?
        .join(absolute.file_name().ok_or("database filename is missing")?);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(&absolute) {
        Ok(file) => {
            file.sync_all()
                .map_err(|_| "cannot initialize database file")?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("cannot initialize database file"),
    }
    check_file(&absolute)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = absolute.as_os_str().to_os_string();
        name.push(suffix);
        let sidecar = PathBuf::from(name);
        if fs::symlink_metadata(&sidecar).is_ok() {
            check_file(&sidecar)?;
        }
    }
    Ok(absolute)
}

fn check_file(path: &Path) -> Result<(), &'static str> {
    let info = fs::symlink_metadata(path).map_err(|_| "cannot inspect database file")?;
    if !info.is_file() || info.file_type().is_symlink() {
        return Err("database and journal paths must be regular files, not links");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if info.permissions().mode() & 0o077 != 0 {
            return Err("database files must be private (mode 0600)");
        }
        if info.nlink() != 1 {
            return Err("database files must not have hard links");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "ex-agent-store-path-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
        fn database(&self) -> PathBuf {
            self.0.join("sessions.sqlite")
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn creates_private_directory_and_database_without_exposing_path_in_errors() {
        let dir = Directory::new();
        let database = prepare(&dir.database()).unwrap();
        assert!(database.is_file());
        assert_eq!(prepare(&dir.database()).unwrap(), database);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&dir.0).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&database).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_public_existing_directories_and_files_without_chmod() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Directory::new();
        prepare(&dir.database()).unwrap();
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(prepare(&dir.database())
            .unwrap_err()
            .contains("directory must be private"));
        assert_eq!(
            fs::metadata(&dir.0).unwrap().permissions().mode() & 0o777,
            0o755
        );
        fs::set_permissions(&dir.0, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(dir.database(), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(prepare(&dir.database())
            .unwrap_err()
            .contains("files must be private"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_for_database_and_sidecar_files() {
        use std::os::unix::fs::symlink;
        let dir = Directory::new();
        let database = prepare(&dir.database()).unwrap();
        let target = dir.0.join("other.sqlite");
        fs::rename(&database, &target).unwrap();
        symlink(&target, &database).unwrap();
        assert!(prepare(&database).unwrap_err().contains("not links"));
        fs::remove_file(&database).unwrap();
        fs::rename(&target, &database).unwrap();
        symlink(&database, dir.0.join("sessions.sqlite-wal")).unwrap();
        assert!(prepare(&database).is_err());
        fs::remove_file(dir.0.join("sessions.sqlite-wal")).unwrap();
        fs::hard_link(&database, &target).unwrap();
        assert!(prepare(&database).unwrap_err().contains("hard links"));
    }
}
