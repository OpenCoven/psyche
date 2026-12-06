//! Bounded input policy for the Build receipt verifier.
use super::{PROFILE_LIMIT, VerificationError};
pub(super) use crate::snapshot::read;
use std::{io, path::Path};

pub(super) fn required(path: &Path, name: &'static str) -> Result<Vec<u8>, VerificationError> {
    read(path, PROFILE_LIMIT).map_err(|error| input_error(error, name))
}

fn input_error(error: io::Error, name: &'static str) -> VerificationError {
    if error.kind() == io::ErrorKind::Unsupported {
        VerificationError::UnsupportedPlatform
    } else {
        VerificationError::Input(name)
    }
}

pub(super) fn optional(
    path: Option<&Path>,
    name: &'static str,
) -> Result<Option<Vec<u8>>, VerificationError> {
    match path.map(|path| read(path, PROFILE_LIMIT)) {
        None => Ok(None),
        Some(Ok(bytes)) => Ok(Some(bytes)),
        Some(Err(err)) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Some(Err(err)) => Err(input_error(err, name)),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use std::process::Command;

    use super::*;

    #[test]
    fn bounds_regular_files_and_rejects_symlinks_directories_and_pipes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let real_dir = root.join("real");
        fs::create_dir(&real_dir).unwrap();
        let file = real_dir.join("input");
        fs::write(&file, [0x00; 4]).unwrap();
        assert_eq!(read(&file, 4).unwrap(), [0x00; 4]);
        assert!(read(&file, 3).is_err());
        assert!(read(&real_dir, 4).is_err());
        assert_eq!(
            optional(Some(&root.join("missing")), "input").unwrap(),
            None
        );

        let link = root.join("link");
        symlink(&file, &link).unwrap();
        assert!(read(&link, 4).is_err());
        let parent_link = root.join("directory-link");
        symlink(&real_dir, &parent_link).unwrap();
        assert!(read(&parent_link.join("input"), 4).is_err());

        let fifo = root.join("fifo");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        assert!(read(&fifo, 4).is_err());
    }
}
