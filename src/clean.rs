use crate::{platform, scan::*};
use std::{collections::HashSet, sync::atomic::Ordering::Relaxed};
pub type Selection = HashSet<Id>;
pub fn covered(db: &Index, s: &Selection, i: Id) -> bool {
    db.ancestors(i).any(|a| s.contains(&a))
}
pub fn toggle(db: &Index, s: &mut Selection, i: Id) -> Result<(), String> {
    if s.remove(&i) {
        return Ok(());
    }
    if db.nodes[i].parent == ROOT {
        return Err("Open the volume to select its files and folders".into());
    }
    if covered(db, s, i) {
        return Err("Included in a selected folder. Deselect that folder first.".into());
    }
    if db.nodes[i].dir {
        s.retain(|&child| !db.ancestors(child).any(|parent| parent == i));
    }
    s.insert(i);
    Ok(())
}
pub fn selects_last_copy(db: &Index, s: &Selection, i: Id) -> bool {
    let all_selected = |group: &Vec<Id>| group.iter().all(|&member| covered(db, s, member));
    if db.nodes[i].dir {
        db.groups.iter().any(|group| {
            group
                .iter()
                .any(|&member| db.ancestors(member).any(|parent| parent == i))
                && all_selected(group)
        })
    } else {
        db.group
            .get(&i)
            .is_some_and(|&index| all_selected(&db.groups[index]))
    }
}
pub fn defaults(db: &Index) -> Selection {
    let mut s = Selection::new();
    for (&i, f) in &db.findings {
        if f.auto && db.allowed(i) && !db.group.contains_key(&i) && !covered(db, &s, i) {
            if db.nodes[i].dir && s.iter().any(|&j| db.ancestors(j).any(|a| a == i)) {
                continue;
            }
            s.insert(i);
            if selects_last_copy(db, &s, i) {
                s.remove(&i);
            }
        }
    }
    s
}
pub(super) fn validate(db: &Index, i: Id, s: &Selection) -> Result<(), String> {
    if db.nodes[i].parent == ROOT || !s.contains(&i) {
        return Err("Invalid selection".into());
    }
    let path = db.path(i);
    let current = || {
        path.parent()
            .is_some_and(|p| p.canonicalize().is_ok_and(|resolved| resolved == p))
            && std::fs::symlink_metadata(&path).is_ok_and(|m| Stamp::of(&m) == db.nodes[i].stamp)
    };
    if !current() {
        return Err("Item changed since scan".into());
    }
    let mut stack = vec![i];
    while let Some(j) = stack.pop() {
        let n = &db.nodes[j];
        if j != i && s.contains(&j)
            || !std::fs::symlink_metadata(db.path(j)).is_ok_and(|m| Stamp::of(&m) == n.stamp)
        {
            return Err("Selection changed since scan".into());
        }
        // A new directory entry can be hidden by coarse filesystem timestamps.
        if n.dir
            && !n.incomplete
            && std::fs::read_dir(db.path(j))
                .and_then(|mut entries| entries.try_fold(0usize, |count, e| e.map(|_| count + 1)))
                .ok()
                != Some(n.children.len())
        {
            return Err("Directory contents changed".into());
        }
        stack.extend(n.children.clone());
    }
    if !current() {
        return Err("Item changed during review".into());
    }
    Ok(())
}
#[derive(Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub moved: usize,
    pub bytes: u64,
}
pub fn apply(db: &Index, s: &Selection, p: &Progress) -> Report {
    let mut report = Report::default();
    for &i in s {
        let path = db.path(i);
        match validate(db, i, s).and_then(|_| platform::trash(&path)) {
            Ok(_) => {
                report.lines.push(format!("Moved   {}", path.display()));
                report.moved += 1;
                report.bytes += db.nodes[i].allocated
            }
            Err(e) => report
                .lines
                .push(format!("Skipped · {e} · {}", path.display())),
        }
        p.checked.fetch_add(1, Relaxed);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Read-only preflight on a local inactive npm project supplied via MACCLEAN_TEST_PROJECT"]
    fn project_preflight() {
        let root = std::path::PathBuf::from(std::env::var_os("MACCLEAN_TEST_PROJECT").unwrap())
            .canonicalize()
            .unwrap();
        let db = scan(
            vec![root.clone()],
            std::env::home_dir().unwrap(),
            false,
            &Progress::default(),
        )
        .unwrap();
        let i = db.nodes[1]
            .children
            .clone()
            .find(|&i| db.nodes[i].name == "node_modules")
            .unwrap();
        let mut s = Selection::new();
        assert!(!defaults(&db).contains(&i));
        assert!(
            db.allowed(i),
            "{}; protected subtree: {}, incomplete: {}",
            db.findings[&i].reason,
            db.nodes[i].unsafe_tree,
            db.nodes[i].incomplete
        );
        toggle(&db, &mut s, i).unwrap();
        validate(&db, i, &s).unwrap();
    }
}
