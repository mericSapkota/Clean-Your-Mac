use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::{
    ffi::CStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub struct Drive {
    pub path: PathBuf,
    pub total: u64,
    pub free: u64,
    pub selected: bool,
}
pub fn drives() -> Vec<Drive> {
    let mut result = Vec::new();
    // getmntinfo owns its buffer until the next call. Copy only local mounts.
    unsafe {
        let mut buf = std::ptr::null_mut();
        let count = libc::getmntinfo(&mut buf, libc::MNT_NOWAIT);
        for i in 0..count {
            let m = &*buf.add(i as usize);
            let path = PathBuf::from(std::ffi::OsStr::from_bytes(
                CStr::from_ptr(m.f_mntonname.as_ptr()).to_bytes(),
            ));
            let selected = path == Path::new("/");
            if selected
                || (path.parent() == Some(Path::new("/Volumes"))
                    && m.f_flags & libc::MNT_LOCAL as u32 != 0)
            {
                result.push(Drive {
                    path,
                    total: m.f_blocks * m.f_bsize as u64,
                    free: m.f_bavail * m.f_bsize as u64,
                    selected,
                });
            }
        }
    }
    result.sort_by_key(|d| !d.selected);
    result
}
pub fn trash(path: &Path) -> Result<PathBuf, String> {
    objc2::rc::autoreleasepool(|_| {
        let name = NSString::from_str(path.to_str().ok_or("Non-UTF8 path")?);
        let url = NSURL::fileURLWithPath_isDirectory(
            &name,
            path.symlink_metadata().map_err(|e| e.to_string())?.is_dir(),
        );
        if unsafe { CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) }.to_bytes()
            != path.as_os_str().as_bytes()
        {
            return Err("Path representation differs".into());
        }
        let mut dest = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut dest))
            .map_err(|e| e.to_string())?;
        Ok(dest
            .map(|u| {
                PathBuf::from(std::ffi::OsStr::from_bytes(
                    unsafe { CStr::from_ptr(u.fileSystemRepresentation().as_ptr()) }.to_bytes(),
                ))
            })
            .unwrap_or_default())
    })
}

// Opt-in and local only. Never invoke a shell, a remote context or a prune operation.
pub fn docker_usage() -> String {
    use std::process::{Command, Stdio};
    let binary = "/Applications/Docker.app/Contents/Resources/bin/docker";
    let mut cmd = Command::new(binary);
    cmd.env_remove("DOCKER_CONTEXT")
        .env_remove("DOCKER_HOST")
        .args([
            "--host",
            "unix:///var/run/docker.sock",
            "system",
            "df",
            "--format",
            "{{.Type}}: {{.Size}} total, {{.Reclaimable}} reclaimable",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return "Docker Desktop CLI unavailable.".into();
    };
    for _ in 0..100 {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return child
                    .wait_with_output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
            }
            Ok(Some(_)) => return "Could not query the local Docker socket.".into(),
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    "Docker did not respond within 10 seconds.".into()
}
