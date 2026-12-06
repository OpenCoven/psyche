//! Snapshot local inputs once. The verifier and store consume those same bytes.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

#[cfg(unix)]
fn open_regular(path: &Path) -> io::Result<File> {
    use std::path::Component;

    use rustix::fs::{Mode, OFlags, open, openat};

    // Bind each parent directory to an open descriptor. NOFOLLOW on the leaf alone
    // would allow an intermediate directory to be replaced with a symlink.
    let path = std::path::absolute(path)?;
    // macOS publishes /tmp, /var and /etc as aliases to root-owned /private directories.
    #[cfg(target_os = "macos")]
    let path = if ["/tmp", "/var", "/etc"].iter().any(|p| path.starts_with(p)) {
        Path::new("/private").join(path.strip_prefix("/").map_err(io::Error::other)?)
    } else {
        path
    };
    let base =
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NOCTTY;
    let mut parent = open("/", base | OFlags::DIRECTORY, Mode::empty())?;
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        match component {
            Component::RootDir | Component::CurDir => continue,
            Component::Normal(_) | Component::ParentDir => {}
            Component::Prefix(_) => return Err(io::Error::other("invalid input path")),
        }
        let name = component.as_os_str();
        if components.peek().is_none() {
            return Ok(openat(parent, name, base, Mode::empty())?.into());
        }
        parent = openat(&parent, name, base | OFlags::DIRECTORY, Mode::empty())?;
    }
    Err(io::Error::other("expected file path"))
}

#[cfg(not(unix))]
fn open_regular(_path: &Path) -> io::Result<File> {
    // Neither negotiated binary runs on this platform. Avoid opening device paths or pipes.
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = open_regular(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(io::Error::other("input exceeds regular-file bounds"));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("input grew beyond bound"));
    }
    Ok(bytes)
}
