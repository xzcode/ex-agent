use crate::LocalError;
use serde::Serialize;
use sha2::{Digest, Sha256};
#[cfg(target_os = "linux")]
use std::{
    ffi::CString,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub enum WriteCondition {
    CreateOnly,
    MatchSha256(String),
}
#[derive(Clone, Debug, Serialize)]
pub struct FileChange {
    pub path: String,
    pub old_sha256: Option<String>,
    pub new_sha256: String,
    pub bytes_written: usize,
    pub diff: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceEntry {
    pub path: String,
    pub kind: String,
    pub bytes: u64,
}
#[derive(Clone, Debug, Serialize)]
pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub text: String,
}
pub struct Workspace {
    root: PathBuf,
    #[cfg(target_os = "linux")]
    file: File,
    write_lock: Mutex<()>,
}
impl Workspace {
    pub fn open(root: impl AsRef<Path>) -> Result<Arc<Self>, LocalError> {
        #[cfg(not(target_os = "linux"))]
        {
            let _ = root;
            Err(LocalError::Unavailable(
                "descriptor-confined file tools require Linux openat2".into(),
            ))
        }
        #[cfg(target_os = "linux")]
        {
            let root = root.as_ref().canonicalize().map_err(LocalError::from_io)?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&root)
                .map_err(LocalError::from_io)?;
            let workspace = Arc::new(Self {
                root,
                file,
                write_lock: Mutex::new(()),
            });
            workspace.open_relative(".", libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            Ok(workspace)
        }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn relative(&self, requested: &str) -> Result<String, LocalError> {
        if requested.is_empty() || requested.contains(['\0', '\\']) {
            return Err(LocalError::Denied("invalid workspace path".into()));
        }
        let path = Path::new(requested);
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::Prefix(_)))
        {
            return Err(LocalError::Denied("workspace traversal is denied".into()));
        }
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.root)
                .map_err(|_| LocalError::Denied("path is outside workspace".into()))?
        } else {
            path
        };
        let parts: Vec<_> = relative
            .components()
            .filter_map(|component| match component {
                Component::Normal(value) => Some(value),
                Component::CurDir => None,
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            return Ok(".".into());
        }
        let result = parts
            .iter()
            .map(|part| {
                part.to_str()
                    .ok_or_else(|| LocalError::Invalid("paths must be UTF-8".into()))
            })
            .collect::<Result<Vec<_>, _>>()?
            .join("/");
        Ok(result)
    }
    pub fn check_root(&self) -> Result<(), LocalError> {
        #[cfg(not(target_os = "linux"))]
        {
            Err(LocalError::Unavailable("Linux required".into()))
        }
        #[cfg(target_os = "linux")]
        {
            let named = std::fs::symlink_metadata(&self.root).map_err(LocalError::from_io)?;
            let pinned = self.file.metadata().map_err(LocalError::from_io)?;
            if named.file_type().is_symlink()
                || !named.is_dir()
                || named.dev() != pinned.dev()
                || named.ino() != pinned.ino()
            {
                return Err(LocalError::Denied("workspace root identity changed".into()));
            }
            Ok(())
        }
    }
    pub fn check_scope(&self, context: &agent_protocol::ExecutionContext) -> Result<(), String> {
        self.check_root().map_err(|error| error.to_string())?;
        if context.workspace.as_deref() != self.root.to_str() {
            return Err("execution workspace does not match descriptor boundary".into());
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn root_fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
    #[cfg(target_os = "linux")]
    fn open_relative(&self, path: &str, flags: i32, mode: u32) -> Result<File, LocalError> {
        self.check_root()?;
        let path = self.relative(path)?;
        open_at(self.file.as_raw_fd(), &path, flags, mode)
    }
    pub fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, LocalError> {
        if max_bytes == 0 || max_bytes > 16 * 1024 * 1024 {
            return Err(LocalError::Invalid(
                "read size limit must be between 1 and 16 MiB".into(),
            ));
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            Err(LocalError::Unavailable("Linux required".into()))
        }
        #[cfg(target_os = "linux")]
        {
            let file = self.open_relative(path, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
            regular(&file)?;
            if file.metadata().map_err(LocalError::from_io)?.len() > max_bytes as u64 {
                return Err(LocalError::Invalid("file exceeds read limit".into()));
            }
            let mut output = Vec::new();
            file.take(max_bytes as u64 + 1)
                .read_to_end(&mut output)
                .map_err(LocalError::from_io)?;
            if output.len() > max_bytes {
                return Err(LocalError::Invalid("file grew beyond read limit".into()));
            }
            Ok(output)
        }
    }
    pub fn read_text(&self, path: &str, max_bytes: usize) -> Result<String, LocalError> {
        String::from_utf8(self.read_bytes(path, max_bytes)?)
            .map_err(|_| LocalError::Invalid("file is not UTF-8 text".into()))
    }
    pub fn hash(&self, path: &str) -> Result<String, LocalError> {
        Ok(sha256(&self.read_bytes(path, 16 * 1024 * 1024)?))
    }
    pub fn write_atomic(
        &self,
        path: &str,
        content: &[u8],
        condition: WriteCondition,
    ) -> Result<FileChange, LocalError> {
        if content.len() > 16 * 1024 * 1024 {
            return Err(LocalError::Invalid("write exceeds 16 MiB limit".into()));
        }
        let path = self.relative(path)?;
        if path == "." {
            return Err(LocalError::Denied("workspace root is not a file".into()));
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (content, condition);
            Err(LocalError::Unavailable("Linux required".into()))
        }
        #[cfg(target_os = "linux")]
        {
            let _guard = self
                .write_lock
                .lock()
                .map_err(|_| LocalError::Io("workspace lock unavailable".into()))?;
            let _flock = Flock::acquire(self.root_fd())?;
            let (parent, name) = path.rsplit_once('/').unwrap_or((".", path.as_str()));
            let parent = self.open_relative(parent, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            let old = match self.read_bytes(&path, 16 * 1024 * 1024) {
                Ok(bytes) => Some(bytes),
                Err(LocalError::NotFound) => None,
                Err(error) => return Err(error),
            };
            let old_hash = old.as_ref().map(|bytes| sha256(bytes));
            match &condition {
                WriteCondition::CreateOnly if old.is_some() => {
                    return Err(LocalError::Denied(
                        "file exists; an expected SHA-256 is required to overwrite".into(),
                    ))
                }
                WriteCondition::MatchSha256(expected) if old_hash.as_ref() != Some(expected) => {
                    return Err(LocalError::Denied(
                        "file SHA-256 precondition failed".into(),
                    ))
                }
                _ => {}
            }
            let temporary = format!(".ex-agent-write-{}", uuid::Uuid::new_v4());
            let temp_name = CString::new(temporary.clone()).unwrap();
            let target_name = CString::new(name).unwrap();
            let mut temporary_file = open_at(
                parent.as_raw_fd(),
                &temporary,
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
                0o600,
            )?;
            let outcome = (|| {
                if old.is_some() {
                    let original =
                        self.open_relative(&path, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
                    regular(&original)?;
                    let mode = original.metadata().map_err(LocalError::from_io)?.mode() & 0o777;
                    temporary_file
                        .set_permissions(std::fs::Permissions::from_mode(mode))
                        .map_err(LocalError::from_io)?;
                }
                temporary_file
                    .write_all(content)
                    .map_err(LocalError::from_io)?;
                temporary_file.sync_all().map_err(LocalError::from_io)?;
                self.check_root()?;
                // Recheck after writing the replacement. The advisory workspace lock coordinates this API,
                // while the supplied hash also detects external edits made before this check.
                let current = match self.hash(&path) {
                    Ok(hash) => Some(hash),
                    Err(LocalError::NotFound) => None,
                    Err(error) => return Err(error),
                };
                if current != old_hash {
                    return Err(LocalError::Denied(
                        "file changed while preparing replacement".into(),
                    ));
                }
                let flags = if matches!(condition, WriteCondition::CreateOnly) {
                    1u32
                } else {
                    0
                }; // RENAME_NOREPLACE
                let renamed = unsafe {
                    libc::syscall(
                        libc::SYS_renameat2,
                        parent.as_raw_fd(),
                        temp_name.as_ptr(),
                        parent.as_raw_fd(),
                        target_name.as_ptr(),
                        flags,
                    )
                };
                if renamed < 0 {
                    return Err(LocalError::from_io(std::io::Error::last_os_error()));
                }
                parent.sync_all().map_err(|_| {
                    LocalError::Unknown(
                        "replacement happened but directory durability could not be confirmed"
                            .into(),
                    )
                })?;
                Ok(FileChange {
                    path: path.clone(),
                    old_sha256: old_hash.clone(),
                    new_sha256: sha256(content),
                    bytes_written: content.len(),
                    diff: unified_diff(&path, old.as_deref().unwrap_or_default(), content),
                })
            })();
            if outcome.is_err() {
                unsafe {
                    libc::unlinkat(parent.as_raw_fd(), temp_name.as_ptr(), 0);
                }
            }
            outcome
        }
    }
    pub fn list(&self, path: &str, max_entries: usize) -> Result<Vec<WorkspaceEntry>, LocalError> {
        if max_entries == 0 || max_entries > 100_000 {
            return Err(LocalError::Invalid(
                "directory limit must be between 1 and 100000".into(),
            ));
        }
        let path = self.relative(path)?;
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            Err(LocalError::Unavailable("Linux required".into()))
        }
        #[cfg(target_os = "linux")]
        {
            let directory = self.open_relative(&path, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            let mut names = names(&directory, max_entries)?;
            names.sort();
            let mut result = Vec::new();
            for name in names {
                let child = if path == "." {
                    name
                } else {
                    format!("{path}/{name}")
                };
                let file = self.open_relative(&child, libc::O_PATH, 0)?;
                let metadata = file.metadata().map_err(LocalError::from_io)?;
                let kind = if metadata.is_dir() {
                    "directory"
                } else if metadata.is_file() {
                    regular(&file)?;
                    "file"
                } else {
                    return Err(LocalError::Denied("special files are denied".into()));
                };
                result.push(WorkspaceEntry {
                    path: child,
                    kind: kind.into(),
                    bytes: metadata.len(),
                });
            }
            Ok(result)
        }
    }
    pub fn search(
        &self,
        path: &str,
        needle: &str,
        max_results: usize,
    ) -> Result<Vec<SearchHit>, LocalError> {
        if needle.is_empty() || needle.len() > 4096 || max_results == 0 || max_results > 10000 {
            return Err(LocalError::Invalid("invalid search limits".into()));
        }
        let mut directories = vec![self.relative(path)?];
        let mut results = Vec::new();
        let mut scanned = 0;
        while let Some(directory) = directories.pop() {
            for entry in self.list(&directory, 10000)? {
                scanned += 1;
                if scanned > 100_000 {
                    return Err(LocalError::Invalid("workspace scan limit exceeded".into()));
                }
                if entry.kind == "directory" {
                    if !entry
                        .path
                        .split('/')
                        .any(|part| matches!(part, ".git" | "target" | "node_modules"))
                    {
                        directories.push(entry.path);
                    }
                    continue;
                }
                if entry.bytes > 1024 * 1024 {
                    continue;
                }
                let content = match self.read_text(&entry.path, 1024 * 1024) {
                    Ok(text) => text,
                    Err(LocalError::Invalid(_)) => continue,
                    Err(error) => return Err(error),
                };
                for (line, text) in content.lines().enumerate() {
                    if text.contains(needle) {
                        results.push(SearchHit {
                            path: entry.path.clone(),
                            line: line + 1,
                            text: text.chars().take(4096).collect(),
                        });
                        if results.len() >= max_results {
                            return Ok(results);
                        }
                    }
                }
            }
        }
        Ok(results)
    }
    /// A process sees the entire workspace; reject existing links/special files before mounting it.
    pub fn check_process_tree(&self) -> Result<(), LocalError> {
        let mut queue = vec![".".to_owned()];
        let mut count = 0;
        while let Some(path) = queue.pop() {
            for entry in self.list(&path, 100_000)? {
                count += 1;
                if count > 200_000 {
                    return Err(LocalError::Denied(
                        "workspace exceeds process preflight entry limit".into(),
                    ));
                }
                if entry.kind == "directory" {
                    queue.push(entry.path);
                }
            }
        }
        Ok(())
    }
}
pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn unified_diff(path: &str, old: &[u8], new: &[u8]) -> String {
    if old == new {
        return String::new();
    }
    let old = String::from_utf8_lossy(old);
    let new = String::from_utf8_lossy(new);
    let old_lines: Vec<_> = old.lines().collect();
    let new_lines: Vec<_> = new.lines().collect();
    let mut diff = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{},{} +{},{} @@\n",
        usize::from(!old_lines.is_empty()),
        old_lines.len(),
        usize::from(!new_lines.is_empty()),
        new_lines.len()
    );
    for line in old_lines {
        diff.push('-');
        diff.push_str(line);
        diff.push('\n');
    }
    if !old.is_empty() && !old.ends_with('\n') {
        diff.push_str("\\ No newline at end of file\n");
    }
    for line in new_lines {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    if !new.is_empty() && !new.ends_with('\n') {
        diff.push_str("\\ No newline at end of file\n");
    }
    diff
}
#[cfg(target_os = "linux")]
fn regular(file: &File) -> Result<(), LocalError> {
    let metadata = file.metadata().map_err(LocalError::from_io)?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(LocalError::Denied(
            "only single-link regular files are allowed".into(),
        ));
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn open_at(parent: RawFd, path: &str, flags: i32, mode: u32) -> Result<File, LocalError> {
    #[repr(C)]
    struct How {
        flags: u64,
        mode: u64,
        resolve: u64,
    }
    let path = CString::new(path).map_err(|_| LocalError::Invalid("invalid path".into()))?;
    let how = How {
        flags: (flags | libc::O_CLOEXEC | libc::O_NOFOLLOW) as u64,
        mode: mode as u64,
        resolve: 0x08 | 0x04 | 0x02 | 0x01,
    };
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            parent,
            path.as_ptr(),
            &how,
            std::mem::size_of::<How>(),
        )
    };
    if fd < 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ENOSYS) {
            return Err(LocalError::Unavailable(
                "openat2 is unavailable; no path-based fallback".into(),
            ));
        }
        return Err(LocalError::from_io(error));
    }
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}
#[cfg(target_os = "linux")]
fn names(directory: &File, limit: usize) -> Result<Vec<String>, LocalError> {
    let duplicate = unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
    if duplicate < 0 {
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    let dir = unsafe { libc::fdopendir(duplicate) };
    if dir.is_null() {
        unsafe {
            libc::close(duplicate);
        }
        return Err(LocalError::from_io(std::io::Error::last_os_error()));
    }
    struct Close(*mut libc::DIR);
    impl Drop for Close {
        fn drop(&mut self) {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }
    let _guard = Close(dir);
    let mut output = Vec::new();
    loop {
        unsafe {
            *libc::__errno_location() = 0;
        }
        let entry = unsafe { libc::readdir(dir) };
        if entry.is_null() {
            if std::io::Error::last_os_error().raw_os_error() != Some(0) {
                return Err(LocalError::from_io(std::io::Error::last_os_error()));
            }
            break;
        }
        let name = unsafe { std::ffi::CStr::from_ptr((*entry).d_name.as_ptr()) }
            .to_str()
            .map_err(|_| LocalError::Invalid("directory contains non-UTF-8 name".into()))?;
        if name == "." || name == ".." {
            continue;
        }
        output.push(name.to_owned());
        if output.len() > limit {
            return Err(LocalError::Invalid("directory entry limit exceeded".into()));
        }
    }
    Ok(output)
}
#[cfg(target_os = "linux")]
struct Flock(RawFd);
#[cfg(target_os = "linux")]
impl Flock {
    fn acquire(fd: RawFd) -> Result<Self, LocalError> {
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } < 0 {
            return Err(LocalError::Denied(
                "workspace is busy with another file transaction".into(),
            ));
        }
        Ok(Self(fd))
    }
}
#[cfg(target_os = "linux")]
impl Drop for Flock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0, libc::LOCK_UN);
        }
    }
}
