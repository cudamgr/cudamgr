//! One installer per toolkit directory.
//!
//! Two `cudamgr install 12.6` runs started together used to share a single
//! `<artifact>.part` file in the cache and a single destination tree. The artifact
//! race is reproduced on 21 December 2026 with the released `0.6.10` binary: both
//! processes downloaded `cuda_cudart`, one renamed the part file into place, and
//! the other failed with
//!
//! ```text
//! Rename .../cuda_cudart-linux-x86_64-12.6.77-archive.tar.xz.part into place:
//! No such file or directory (os error 2)
//! ```
//!
//! That message names a cache path and not the cause, and it is the good outcome:
//! two processes extracting into the same prefix can interleave their writes and
//! leave a tree that exists but does not match the version it claims to be. The
//! registry fix in `0.6.10` narrowed a different window and is not this one.
//!
//! So installs of the same destination take an exclusive advisory lock. The key is
//! the destination directory, because that is the resource: two installs of
//! different versions write different trees and different artifacts, and must stay
//! parallel. Installs of the same version serialise, and the second one finds the
//! artifacts already in the cache instead of downloading them again.
//!
//! `std::fs::File::lock` is used directly rather than a crate: it was stabilised in
//! Rust 1.89, which is this project's MSRV, and it is an OS advisory lock
//! (`flock` on Unix, `LockFileEx` on Windows) with no stale-lock failure mode,
//! because the kernel releases it when the process dies.

use crate::error::{CudaMgrError, CudaMgrResult, InstallError};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// An exclusive lock held for as long as this value is alive.
///
/// Dropping it releases the lock twice over: `unlock` runs, and closing the file
/// descriptor would release it anyway.
pub struct InstallLock {
    file: File,
    path: PathBuf,
}

impl InstallLock {
    /// Lock the tree that `install_path` points at, waiting for another cudamgr to
    /// finish if it holds it.
    ///
    /// The lock file lives beside the versions directory, not inside it, so that a
    /// tree listing never shows a file that is not part of a toolkit.
    pub async fn acquire(install_path: &Path) -> CudaMgrResult<Self> {
        let path = Self::path_for(install_path)?;
        Self::acquire_path(&path, install_path).await
    }

    /// Lock the tree only if nobody else is working in it.
    ///
    /// `None` means another cudamgr holds it, which is the distinction `gc` needs: the
    /// registry entry is written at the end of an install, so a tree that is being
    /// written right now looks exactly like one left behind by a killed install. The
    /// lock is the only thing that tells them apart, and guessing wrong means deleting
    /// a toolkit out from under a running download.
    pub fn try_acquire(install_path: &Path) -> CudaMgrResult<Option<Self>> {
        let path = Self::path_for(install_path)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to create lock directory {}: {}",
                    dir.display(),
                    e
                )))
            })?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to open lock file {}: {}",
                    path.display(),
                    e
                )))
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file, path })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(CudaMgrError::Install(
                InstallError::Installation(format!("Failed to lock {}: {}", path.display(), e)),
            )),
        }
    }

    /// `<parent of install path>/.locks/<version>.lock`.
    fn path_for(install_path: &Path) -> CudaMgrResult<PathBuf> {
        let parent = install_path.parent().ok_or_else(|| {
            CudaMgrError::Install(InstallError::Installation(format!(
                "Install path {} has no parent directory to lock",
                install_path.display()
            )))
        })?;
        let version = install_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        // A version is digits and dots, but this runs on a path derived from NVIDIA
        // metadata, so anything that is not plainly safe is replaced rather than
        // trusted not to contain a separator.
        let name: String = version
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Ok(parent.join(".locks").join(format!("{}.lock", name)))
    }

    async fn acquire_path(path: &Path, tree: &Path) -> CudaMgrResult<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to create lock directory {}: {}",
                    dir.display(),
                    e
                )))
            })?;
        }

        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|e| {
                CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to open lock file {}: {}",
                    path.display(),
                    e
                )))
            })?;

        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                // Nothing on stdout: a JSON consumer gets exactly one document there,
                // and this is progress information, not output.
                // One wording for install, cuDNN and download: they share the lock,
                // and "installing" would be a lie in two of the three.
                eprintln!(
                    "  Waiting for another cudamgr to finish with {} (lock {})",
                    tree.display(),
                    path.display()
                );
                // Blocking, so it runs off the async runtime. A killed process
                // releases the OS lock, so this cannot wait forever on a crash.
                let file = tokio::task::spawn_blocking(move || {
                    file.lock()?;
                    Ok::<File, io::Error>(file)
                })
                .await
                .map_err(|e| {
                    CudaMgrError::Install(InstallError::Installation(format!(
                        "Lock task failed for {}: {}",
                        path.display(),
                        e
                    )))
                })?
                .map_err(|e| {
                    CudaMgrError::Install(InstallError::Installation(format!(
                        "Failed to take lock on {}: {}",
                        path.display(),
                        e
                    )))
                })?;

                return Ok(Self {
                    file,
                    path: path.to_path_buf(),
                });
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(CudaMgrError::Install(InstallError::Installation(format!(
                    "Failed to take lock on {}: {}",
                    path.display(),
                    e
                ))));
            }
        }

        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    /// The lock file in use, for a message that has to point at something.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        // Closing releases the lock anyway; unlocking explicitly means an early
        // return does not keep a second cudamgr waiting for the rest of this
        // process's lifetime.
        if let Err(e) = self.file.unlock() {
            tracing::debug!(
                "Failed to release install lock {}: {}",
                self.path.display(),
                e
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cudamgr-lock-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join("12.6.3")
    }

    #[tokio::test]
    async fn the_same_tree_cannot_be_installed_twice_at_once() {
        let tree = temp_tree("same");
        let first = InstallLock::acquire(&tree).await.expect("first lock");

        // A second attempt in this process must not get through. `flock` and
        // `LockFileEx` both conflict between two open handles, not merely between two
        // processes, which is what makes this testable at all.
        let path = InstallLock::path_for(&tree).expect("lock path");
        let second = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .expect("open the lock file");
        assert!(
            matches!(second.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "a second installer must not be able to take the lock"
        );

        drop(first);
        assert!(
            second.try_lock().is_ok(),
            "dropping the lock must let the next installer in"
        );
        let _ = std::fs::remove_dir_all(tree.parent().expect("parent"));
    }

    #[tokio::test]
    async fn different_versions_do_not_block_each_other() {
        // The lock key is the destination, so 11.8 and 12.6 must stay parallel: the
        // point of a lock here is to stop two writers on one tree, not to serialise
        // installs that have nothing to do with each other.
        let dir = std::env::temp_dir().join(format!("cudamgr-lock-par-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");

        let eleven = InstallLock::acquire(&dir.join("11.8.0"))
            .await
            .expect("11.8 lock");
        let twelve = InstallLock::acquire(&dir.join("12.6.3"))
            .await
            .expect("12.6 lock must not wait for 11.8");

        assert_ne!(eleven.path(), twelve.path());
        drop(eleven);
        drop(twelve);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_is_not_trusted_to_be_a_safe_file_name() {
        let tree = PathBuf::from("/home/x/.cudamgr/versions/../../etc/passwd");
        let path = InstallLock::path_for(&tree).expect("lock path");
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .to_string();
        assert_eq!(name, "passwd.lock", "a traversal must not escape .locks");
        assert!(path.parent().expect("parent").ends_with(".locks"));
    }
}
