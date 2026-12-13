//! Install folder sizes and free disk space, computed only on request.

use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FolderSize {
    pub bytes: u64,
    pub files: u64,
    /// Some folders or files could not be read (the size is a lower bound).
    pub incomplete: bool,
}

/// Total size of a folder. Links and junctions are not followed, so nothing
/// is counted twice and the walk can't leave the folder.
pub fn folder_size(root: &Path) -> std::io::Result<FolderSize> {
    let meta = std::fs::symlink_metadata(root)?;
    if !meta.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "not a folder"));
    }
    let mut out = FolderSize { bytes: 0, files: 0, incomplete: false };
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            out.incomplete = true;
            continue;
        };
        for e in entries {
            let Ok(e) = e else {
                out.incomplete = true;
                continue;
            };
            let Ok(ft) = e.file_type() else {
                out.incomplete = true;
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                // Junctions report as directories: skip reparse points.
                if is_reparse_point(&e) {
                    continue;
                }
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                out.bytes += m.len();
                out.files += 1;
            } else {
                out.incomplete = true;
            }
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn is_reparse_point(e: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    e.metadata().map(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0).unwrap_or(true)
}

#[cfg(not(windows))]
fn is_reparse_point(_: &std::fs::DirEntry) -> bool {
    false
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveSpace {
    pub root: String,
    pub total: u64,
    pub free: u64,
}

/// Total and free space of the drive holding `path`.
pub fn drive_space(path: &str) -> Option<DriveSpace> {
    let root = drive_root(path)?;
    let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: valid null-terminated path and out pointers.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    (ok != 0).then_some(DriveSpace { root, total, free: avail })
}

/// "D:\Games\X" -> "D:\". Network paths are not supported.
pub fn drive_root(path: &str) -> Option<String> {
    let b = path.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_files_and_skips_missing() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("x.bin"), [0u8; 100]).unwrap();
        std::fs::write(d.path().join("a/b/y.bin"), [0u8; 50]).unwrap();
        let s = folder_size(d.path()).unwrap();
        assert_eq!((s.bytes, s.files, s.incomplete), (150, 2, false));
        assert!(folder_size(&d.path().join("nope")).is_err());
        assert_eq!(drive_root("d:\\Games"), Some("D:\\".into()));
        assert_eq!(drive_root("\\\\server\\share"), None);
        let space = drive_space(&d.path().to_string_lossy()).unwrap();
        assert!(space.total > 0 && space.free <= space.total);
    }
}

#[cfg(test)]
mod timing {
    /// Manual: LAMA_SIZE_DIRS="dir1;dir2" cargo test size_real_folders -- --ignored --nocapture
    #[test]
    #[ignore]
    fn size_real_folders() {
        for d in std::env::var("LAMA_SIZE_DIRS").unwrap_or_default().split(';').filter(|d| !d.is_empty()) {
            let t = std::time::Instant::now();
            let s = super::folder_size(std::path::Path::new(d));
            println!("{d}: {:?} in {} ms", s.map(|s| (s.bytes / 1_000_000, s.files, s.incomplete)), t.elapsed().as_millis());
        }
    }
}
