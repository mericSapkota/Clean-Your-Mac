use crate::scan::*;
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Junk,
    Developer,
    Leftovers,
    Large,
    Duplicates,
}
pub const LARGE: u64 = 100 * 1024 * 1024;
pub const DAY: i64 = 86400;
pub struct Finding {
    pub kind: Kind,
    pub reason: String,
    pub auto: bool,
    pub removable: bool,
}
impl Finding {
    pub fn manual(kind: Kind, reason: &str) -> Self {
        Self {
            kind,
            reason: reason.into(),
            auto: false,
            removable: true,
        }
    }
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
pub fn protected(path: &Path, home: &Path) -> bool {
    protection_reason(path, home).is_some()
}
pub fn protection_reason(path: &Path, home: &Path) -> Option<&'static str> {
    let Ok(rel) = path
        .strip_prefix(home)
        .or_else(|_| path.strip_prefix("/Volumes"))
    else {
        return Some("Outside user cleanup locations");
    };
    if rel.as_os_str().is_empty() || path.to_str().is_none() {
        return Some("Protected root or unsupported path");
    }
    if rel.starts_with("Library")
        && ![
            "Library/Caches",
            "Library/Logs",
            "Library/pnpm/store",
            "Library/Developer/Xcode/DerivedData",
            "Library/Application Support",
        ]
        .iter()
        .any(|p| rel.starts_with(p))
    {
        return Some("Protected Library location");
    }
    // An npm package can itself be named "system". Only relax fuzzy
    // filename matches on source files below an actual package component.
    let mut npm_depth = 0usize;
    rel.iter().find_map(|part| {
        if part == "node_modules" {
            npm_depth = 1;
        } else if npm_depth > 0 && !(npm_depth == 1 && part.as_encoded_bytes().starts_with(b"@")) {
            npm_depth += 1;
        }
        let n = part.to_string_lossy().to_ascii_lowercase();
        let package_source = npm_depth >= 3
            && [".js", ".mjs", ".cjs", ".d.ts", ".jsx", ".tsx", ".ts"]
                .iter()
                .any(|suffix| n.ends_with(suffix));
        let name = n.as_str();
        let reason = match name {
            ".npmrc" => "npm configuration may contain access tokens",
            ".ssh" | ".aws" | ".gnupg" | ".kube" | ".docker" | ".config" | ".netrc" | ".azure"
            | ".password-store" | "credentials" | "keychains" | ".git-credentials" | ".pypirc"
            | ".rubygems" | "kubeconfig" | "login.keychain-db" | "auth.toml" | "keychain"
            | ".zsh_history" | ".bash_history" | "login data" | "cookies" | "wallet.dat"
            | "auth.json" | "tokens.json" | "secrets" => {
                "May contain credentials or private account data"
            }
            ".git" => "Git repository metadata",
            ".trash" | ".trashes" => "Already in Trash",
            "mobile documents" | "cloudstorage" | "dropbox" | "onedrive" | "google drive" => {
                "Cloud storage location"
            }
            "applications" | "private" | "usr" => "System or application location",
            "system" if npm_depth != 2 => "System location",
            _ if n.chars().any(char::is_control) => "Control character in path",
            _ if n.starts_with(".env") => "Environment configuration may contain secrets",
            _ if n.contains("time machine") || !package_source && n.contains("backup") => {
                "Name matches a backup protection rule"
            }
            _ if !package_source
                && ["password", "credential", "secret"]
                    .iter()
                    .any(|word| n.contains(word)) =>
            {
                "Name matches a credential protection rule"
            }
            _ if n.contains("keychain")
                || ["id_ecdsa", "id_dsa", "id_ed25519", "id_rsa"]
                    .iter()
                    .any(|s| n.starts_with(s))
                || [".pem", ".key", ".p12", ".pfx", ".kdbx"]
                    .iter()
                    .any(|s| n.ends_with(s)) =>
            {
                "Key or credential store"
            }
            _ if [
                ".app",
                ".framework",
                ".photoslibrary",
                ".sparsebundle",
                ".bundle",
                ".timemachine",
                ".appex",
            ]
            .iter()
            .any(|s| n.ends_with(s)) =>
            {
                "Protected bundle or library"
            }
            _ => return None,
        };
        Some(reason)
    })
}
fn child(db: &Index, i: Id, name: &str) -> Option<Id> {
    db.nodes[i]
        .children
        .clone()
        .find(|&c| db.nodes[c].name == name)
}
pub fn active_paths() -> Option<Vec<PathBuf>> {
    let out = Command::new("/usr/sbin/lsof")
        .args([
            "-nP",
            "-a",
            "-u",
            &unsafe { libc::geteuid() }.to_string(),
            "-d",
            "cwd",
            "-Fn",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let paths: Vec<_> = String::from_utf8(out.stdout)
        .ok()?
        .lines()
        .filter_map(|l| l.strip_prefix("n/").map(|s| Path::new("/").join(s)))
        .collect();
    (!paths.is_empty()).then_some(paths)
}
fn developer(db: &Index, i: Id, active: Option<&[PathBuf]>, time: i64) -> Finding {
    let n = &db.nodes[i];
    let parent = n.parent;
    let project = db.path(parent);
    let mut latest = n.latest;
    let mut reason = None;
    let node = n.name == "node_modules";
    for c in db.nodes[parent].children.clone() {
        let other = &db.nodes[c];
        if matches!(
            other.name.to_str(),
            Some("dist" | ".next" | "build" | "coverage" | ".cache")
        ) {
            continue;
        }
        if other.incomplete {
            reason = Some("Incomplete activity data")
        }
        if other.name == ".git" {
            if let Some(head) = child(db, c, "logs").and_then(|j| child(db, j, "HEAD")) {
                latest = latest.max(db.nodes[head].latest)
            } else {
                reason = Some("Git activity unknown")
            }
        } else {
            latest = latest.max(other.latest)
        }
    }
    if node {
        if child(db, parent, "package.json").is_none()
            || ![
                "package-lock.json",
                "yarn.lock",
                "pnpm-lock.yaml",
                "bun.lock",
                "bun.lockb",
            ]
            .iter()
            .any(|s| child(db, parent, s).is_some())
        {
            reason = Some("Missing manifest or lockfile")
        }
        if db.ancestors(parent).skip(1).any(|j| {
            child(db, j, "package.json").is_some() || child(db, j, "pnpm-workspace.yaml").is_some()
        }) || child(db, parent, "pnpm-workspace.yaml").is_some()
        {
            reason = Some("Shared workspace")
        }
    }
    if db.nodes[parent].incomplete || latest <= 0 || n.incomplete {
        reason = Some("Incomplete activity data")
    }
    match active {
        None => reason = Some("Process activity unknown"),
        Some(v) if v.iter().any(|p| p.starts_with(&project)) => {
            reason = Some("Active working directory")
        }
        _ => {}
    }
    let days = (time - latest).max(0) / DAY;
    if days < 90 && reason.is_none() {
        reason = Some("Recent project activity")
    }
    let date = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::gmtime_r(&latest, &mut tm);
        format!(
            "{:04}-{:02}-{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        )
    };
    Finding {
        kind: Kind::Developer,
        auto: false,
        removable: reason.is_none(),
        reason: format!(
            "{} · {date} UTC · {days}d",
            reason.unwrap_or("Inactive project")
        ),
    }
}
fn app_ids(db: &Index, progress: &Progress) -> HashSet<String> {
    let mut ids = HashSet::new();
    for n in &db.nodes {
        if progress.check().is_err() {
            break;
        }
        if !n.dir || !n.name.as_encoded_bytes().ends_with(b".app") {
            continue;
        }
        let name = n
            .name
            .to_string_lossy()
            .trim_end_matches(".app")
            .to_lowercase();
        ids.insert(name);
        let p = db.path(n.parent).join(&n.name).join("Contents/Info.plist");
        if !p.starts_with("/Applications")
            && !p.starts_with(db.home.join("Applications"))
            && !p.starts_with("/System/Applications")
        {
            continue;
        }
        if !p
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 4 * 1024 * 1024)
        {
            continue;
        }
        if let Ok(o) = Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
            .arg(p)
            .output()
            && o.status.success()
        {
            ids.insert(String::from_utf8_lossy(&o.stdout).trim().to_lowercase());
        }
    }
    ids
}
pub fn classify(db: &mut Index, p: &Progress) -> io::Result<()> {
    let time = now();
    let mut active = None;
    let mut apps = None;
    let mut generated = HashSet::new();
    for i in 1..db.nodes.len() {
        p.check()?;
        let n = &db.nodes[i];
        if generated.contains(&n.parent) {
            if n.dir {
                generated.insert(i);
            }
            // Never let another view bypass the project-level eligibility checks.
            if n.large() {
                let mut item = Finding::manual(Kind::Large, "Managed by project dependencies");
                item.removable = false;
                db.findings.insert(i, item);
            }
            db.nodes[i].managed = true;
            continue;
        }
        if n.special || (n.size == 0 && !n.large()) || n.parent == 0 {
            continue;
        }
        let name = n.name.to_string_lossy();
        let mut f = None;
        if !n.protected
            && n.dir
            && (name == "node_modules"
                || name == "target" && child(db, n.parent, "Cargo.toml").is_some()
                || name == ".venv" && child(db, i, "pyvenv.cfg").is_some())
        {
            generated.insert(i);
            f = Some(developer(
                db,
                i,
                active.get_or_insert_with(active_paths).as_deref(),
                time,
            ));
        } else if !n.protected && (n.dir || name.ends_with(".log") || name.ends_with(".tmp")) {
            let path = db.path(i);
            let rel = path.strip_prefix(&db.home).unwrap_or(&path);
            let age = time - n.latest;
            if n.dir
                && (name == "__pycache__"
                    || rel == Path::new(".npm/_cacache")
                    || rel == Path::new("Library/pnpm/store")
                    || rel == Path::new(".pnpm-store")
                    || rel == Path::new(".cache/pip")
                    || rel == Path::new(".cache/yarn")
                    || rel == Path::new(".cargo/registry/cache")
                    || rel.parent() == Some(Path::new("Library/Developer/Xcode/DerivedData")))
            {
                f = Some(Finding::manual(
                    Kind::Developer,
                    "Generated build or package cache",
                ));
            } else if n.dir && rel.parent() == Some(Path::new("Library/Caches")) {
                let mut item = Finding::manual(Kind::Junk, "App cache · check before removing");
                if matches!(name.as_ref(), "pip" | "Homebrew" | "Yarn" | "node-gyp")
                    && age >= 30 * DAY
                    && n.latest > 0
                {
                    item.auto = true;
                    item.reason = "Package cache · unused for 30+ days".into()
                }
                f = Some(item);
            } else if !n.dir
                && age >= 30 * DAY
                && n.latest > 0
                && ((rel.starts_with("Library/Logs") && name.ends_with(".log"))
                    || (rel.starts_with("Library/Caches") && name.ends_with(".tmp")))
            {
                let mut item = Finding::manual(Kind::Junk, "Old log or temporary file · 30+ days");
                item.auto = true;
                f = Some(item)
            } else if n.dir
                && rel.parent() == Some(Path::new("Library/Application Support"))
                && name.matches('.').count() >= 2
                && !name.starts_with("com.apple.")
                && !apps
                    .get_or_insert_with(|| app_ids(db, p))
                    .contains(&name.to_lowercase())
            {
                f = Some(Finding::manual(
                    Kind::Leftovers,
                    "Possible leftover · app ID not found locally. Check saved data",
                ));
            }
        }
        if f.is_none() && n.large() {
            f = Some(Finding::manual(Kind::Large, "Large file · 100 MiB or more"))
        }
        if let Some(item) = f {
            db.findings.insert(i, item);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_boundary() {
        let mut db = Index::default();
        db.nodes.push(Node {
            children: 1..2,
            ..Default::default()
        });
        db.nodes.push(Node {
            parent: 0,
            name: "project".into(),
            children: 2..6,
            ..Default::default()
        });
        for name in ["node_modules", "package.json", "yarn.lock", "index.js"] {
            db.nodes.push(Node {
                name: name.into(),
                parent: 1,
                latest: DAY,
                ..Default::default()
            })
        }
        for days in [89, 90, 91] {
            assert_eq!(
                developer(&db, 2, Some(&[]), (days + 1) * DAY).removable,
                days >= 90
            )
        }
        assert!(!developer(&db, 2, None, 100 * DAY).removable);
        assert!(!developer(&db, 2, Some(&["project/src".into()]), 100 * DAY).removable);
        db.nodes[5].latest = 99 * DAY;
        assert!(!developer(&db, 2, Some(&[]), 100 * DAY).removable);
    }
}
