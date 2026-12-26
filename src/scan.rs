use crate::rules;
use rayon::prelude::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{self, Read},
    os::{
        macos::fs::MetadataExt as MacMeta,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};
pub type Id = usize;
pub const ROOT: usize = 0;
#[derive(Default)]
pub struct Progress {
    pub stop: AtomicBool,
    pub files: AtomicUsize,
    pub phase: AtomicUsize,
    pub checked: AtomicUsize,
}
impl Progress {
    pub fn check(&self) -> io::Result<()> {
        if self.stop.load(Relaxed) {
            Err(io::Error::other("Cancelled"))
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stamp {
    pub dev: u64,
    pub ino: u64,
    modified: (i64, i64),
    change: (i64, i64),
    pub len: u64,
}
impl Stamp {
    pub fn of(m: &Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            modified: (m.mtime(), m.mtime_nsec()),
            change: (m.ctime(), m.ctime_nsec()),
            len: m.len(),
        }
    }
}
#[derive(Default)]
pub struct Node {
    pub name: OsString,
    pub parent: Id,
    pub stamp: Stamp,
    pub size: u64,
    pub allocated: u64,
    pub first_blocker: Option<std::num::NonZeroUsize>,
    pub other_owner: bool,
    pub hard_link: bool,
    pub children: std::ops::Range<Id>,
    pub dir: bool,
    pub protected: bool,
    pub incomplete: bool,
    pub unsafe_tree: bool,
    pub special: bool,
    pub managed: bool,
    pub latest: i64,
}
#[derive(Default)]
pub struct Index {
    pub nodes: Vec<Node>,
    pub issues: Vec<String>,
    pub errors: usize,
    pub findings: HashMap<Id, rules::Finding>,
    pub groups: Vec<Vec<Id>>,
    pub group: HashMap<Id, usize>,
    pub deep: bool,
    pub home: PathBuf,
}
impl Node {
    pub fn large(&self) -> bool {
        !self.dir && self.allocated >= rules::LARGE
    }
}
impl Index {
    pub fn path(&self, mut id: Id) -> PathBuf {
        let mut names = vec![];
        while id != ROOT {
            let n = &self.nodes[id];
            names.push(&n.name);
            id = n.parent;
        }
        names.into_iter().rev().collect()
    }
    pub fn issue(&mut self, msg: String) {
        self.errors += 1;
        if self.issues.len() < 2000 {
            self.issues.push(msg)
        }
    }
    pub fn ancestors(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        std::iter::successors(Some(id), |&i| (i != ROOT).then(|| self.nodes[i].parent))
    }
    pub fn allowed(&self, i: Id) -> bool {
        let n = &self.nodes[i];
        !n.protected
            && !n.unsafe_tree
            && !n.incomplete
            && !n.special
            && !n.managed
            && self.findings.get(&i).is_some_and(|f| f.removable)
    }
    pub fn current(&self, i: Id) -> bool {
        let p = self.path(i);
        p.canonicalize().is_ok_and(|v| v == p)
            && fs::symlink_metadata(p).is_ok_and(|m| Stamp::of(&m) == self.nodes[i].stamp)
    }
}
fn ignored(p: &Path) -> bool {
    matches!(
        p.to_str(),
        Some("/dev" | "/Volumes" | "/System/Volumes" | "/net" | "/Network" | "/automount")
    )
}
fn list(p: &Path, progress: &Progress) -> io::Result<Vec<io::Result<(OsString, Metadata)>>> {
    let mut items = Vec::new();
    for entry in fs::read_dir(p)? {
        progress.check()?;
        items.push(entry.and_then(|e| {
            Ok((
                e.file_name(),
                e.metadata()
                    .map_err(|err| io::Error::other(format!("{}: {err}", e.path().display())))?,
            ))
        }));
    }
    items.sort_unstable_by(|a, b| {
        a.as_ref()
            .ok()
            .map(|v| &v.0)
            .cmp(&b.as_ref().ok().map(|v| &v.0))
    });
    Ok(items)
}
pub fn scan(
    roots: Vec<PathBuf>,
    home: PathBuf,
    deep: bool,
    progress: &Progress,
) -> io::Result<Index> {
    let mut db = Index {
        home,
        deep,
        ..Default::default()
    };
    db.nodes.push(Node {
        dir: true,
        protected: true,
        ..Default::default()
    });
    let mut queue = VecDeque::new();
    let mut volumes = HashSet::new();
    for root in roots {
        progress.check()?;
        let m = match fs::symlink_metadata(&root) {
            Ok(m) if m.is_dir() => m,
            _ => {
                db.issue(format!("Unavailable: {}", root.display()));
                continue;
            }
        };
        volumes.insert(m.dev());
        if root == Path::new("/") {
            if let Ok(data) = fs::metadata("/System/Volumes/Data") {
                volumes.insert(data.dev());
            }
        }
        queue.push_back(db.nodes.len());
        db.nodes.push(Node {
            name: root.into_os_string(),
            dir: true,
            protected: true,
            stamp: Stamp::of(&m),
            ..Default::default()
        });
    }
    db.nodes[0].children = 1..db.nodes.len();
    let uid = unsafe { libc::geteuid() };
    let mut links = HashSet::new();
    while !queue.is_empty() {
        progress.check()?;
        let batch: Vec<_> = queue
            .drain(..queue.len().min(48))
            .map(|i| (i, db.path(i)))
            .collect();
        let listings: Vec<_> = batch
            .par_iter()
            .map(|(id, p)| {
                let m = fs::symlink_metadata(p)?;
                let st = db.nodes[*id].stamp;
                if !m.is_dir() || m.dev() != st.dev || m.ino() != st.ino {
                    return Err(io::Error::other("Folder changed"));
                }
                list(p, progress)
            })
            .collect();
        for ((id, path), result) in batch.into_iter().zip(listings) {
            progress.check()?;
            let entries = match result {
                Ok(e) => e,
                Err(e) => {
                    db.issue(format!("{}: {e}", path.display()));
                    db.nodes[id].incomplete = true;
                    continue;
                }
            };
            let start = db.nodes.len();
            for item in entries {
                progress.check()?;
                let (name, m) = match item {
                    Ok(v) => v,
                    Err(e) => {
                        db.issue(format!("{}: {e}", path.display()));
                        db.nodes[id].incomplete = true;
                        continue;
                    }
                };
                let p = path.join(&name);
                if ignored(&p) {
                    continue;
                }
                if !volumes.contains(&m.dev()) {
                    db.nodes[id].incomplete = true;
                    db.issue(format!("Other mount: {}", p.display()));
                    continue;
                }
                let dir = m.is_dir();
                let linked = m.is_file() && m.nlink() > 1;
                let repeated = linked && !links.insert((m.dev(), m.ino()));
                // SF_DATALESS marks placeholders that may trigger a download.
                let dataless = m.st_flags() & 0x40000000 != 0;
                let special = !dir && !m.is_file() || dataless || repeated;
                let size = if m.is_file() && !repeated { m.len() } else { 0 };
                let protected = rules::protected(&p, &db.home) || linked || m.uid() != uid;
                if dataless {
                    db.issue(format!("Offline: {}", p.display()))
                }
                if dir && !special {
                    queue.push_back(db.nodes.len())
                } else if m.is_file() {
                    progress.files.fetch_add(1, Relaxed);
                }
                db.nodes.push(Node {
                    name,
                    parent: id,
                    stamp: Stamp::of(&m),
                    dir,
                    protected,
                    size,
                    allocated: if m.is_file() && !repeated {
                        m.blocks().saturating_mul(512)
                    } else {
                        0
                    },
                    other_owner: m.uid() != uid,
                    hard_link: linked,
                    special,
                    latest: m.mtime(),
                    incomplete: dataless,
                    ..Default::default()
                });
            }
            db.nodes[id].children = start..db.nodes.len();
        }
    }
    progress.phase.store(1, Relaxed);
    // Parents precede children in the arena. Fold up once, without following links.
    for i in (1..db.nodes.len()).rev() {
        progress.check()?;
        let n = &db.nodes[i];
        let (size, bad, incomplete, latest) =
            (n.size, n.protected || n.unsafe_tree, n.incomplete, n.latest);
        let par = n.parent;
        let allocated = n.allocated;
        let blocker = if n.protected {
            std::num::NonZeroUsize::new(i)
        } else {
            n.first_blocker
        };
        let parent = &mut db.nodes[par];
        parent.size = parent.size.saturating_add(size);
        parent.allocated = parent.allocated.saturating_add(allocated);
        // Siblings were sorted by name. Reverse traversal leaves the first blocked branch.
        if blocker.is_some() {
            parent.first_blocker = blocker;
        }
        parent.unsafe_tree |= bad;
        parent.incomplete |= incomplete;
        parent.latest = parent.latest.max(latest);
    }
    rules::classify(&mut db, progress)?;
    if deep {
        duplicates(&mut db, progress)?;
    }
    progress.check()?;
    Ok(db)
}
fn open(db: &Index, id: Id) -> io::Result<File> {
    let f = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(db.path(id))?;
    let m = f.metadata()?;
    if !m.is_file() || Stamp::of(&m) != db.nodes[id].stamp {
        return Err(io::Error::other("File changed"));
    }
    Ok(f)
}
fn digest(db: &Index, i: Id, p: &Progress) -> io::Result<blake3::Hash> {
    let mut f = open(db, i)?;
    let mut buf = vec![0; 128 * 1024];
    let mut hash = blake3::Hasher::new();
    loop {
        p.check()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    if Stamp::of(&f.metadata()?) != db.nodes[i].stamp {
        return Err(io::Error::other("Changed during hashing"));
    }
    Ok(hash.finalize())
}
pub fn identical(db: &Index, a: Id, b: Id, p: &Progress) -> io::Result<bool> {
    if db.nodes[a].size != db.nodes[b].size {
        return Ok(false);
    }
    let (mut f, mut g) = (open(db, a)?, open(db, b)?);
    let (mut x, mut y) = (vec![0; 65536], vec![0; 65536]);
    loop {
        p.check()?;
        let n = f.read(&mut x)?;
        if n == 0 {
            break;
        }
        g.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
    Ok(db.current(a) && db.current(b))
}
fn duplicates(db: &mut Index, p: &Progress) -> io::Result<()> {
    p.phase.store(2, Relaxed);
    let mut sizes = HashMap::<u64, Vec<Id>>::new();
    for (i, n) in db.nodes.iter().enumerate() {
        p.check()?;
        if !n.dir && !n.special && !n.managed && !n.protected && n.size > 0 {
            sizes.entry(n.size).or_default().push(i)
        }
    }
    for ids in sizes.into_values().filter(|v| v.len() > 1) {
        let mut hashes = HashMap::<_, Vec<Id>>::new();
        for i in ids {
            p.check()?;
            p.checked.fetch_add(1, Relaxed);
            match digest(db, i, p) {
                Ok(h) => hashes.entry(h).or_default().push(i),
                Err(e) => db.issue(format!("{}: {e}", db.path(i).display())),
            }
        }
        for group in hashes.into_values().filter(|v| v.len() > 1) {
            let a = group[0];
            let mut verified = vec![a];
            for &b in &group[1..] {
                p.check()?;
                match identical(db, a, b, p) {
                    Ok(true) => verified.push(b),
                    _ => db.issue(format!("Could not verify {}", db.path(b).display())),
                }
            }
            if verified.len() > 1 {
                for &id in &verified {
                    db.group.insert(id, db.groups.len());
                    db.findings.entry(id).or_insert_with(|| {
                        rules::Finding::manual(rules::Kind::Duplicates, "Verified equal content")
                    });
                }
                db.groups.push(verified);
            }
        }
    }
    Ok(())
}
