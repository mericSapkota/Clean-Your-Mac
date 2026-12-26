use super::*;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};
use tempfile::TempDir;
fn temp() -> (TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().canonicalize().unwrap();
    (d, path)
}
fn scan_at(p: &Path, deep: bool) -> Index {
    scan(vec![p.to_owned()], p.to_owned(), deep, &Progress::default()).unwrap()
}
fn id(db: &Index, name: &str) -> Id {
    db.nodes.iter().position(|n| n.name == name).unwrap()
}
#[test]
fn hidden_loop_links_and_cancel() {
    let (_t, p) = temp();
    fs::create_dir(p.join(".test")).unwrap();
    fs::write(p.join(".test/data"), "hello").unwrap();
    fs::hard_link(p.join(".test/data"), p.join("link")).unwrap();
    symlink(&p, p.join(".test/loop")).unwrap();
    let db = scan_at(&p, true);
    assert_eq!(db.nodes[0].size, 5);
    assert!(db.groups.is_empty());
    assert_eq!(db.nodes.len(), 6);
    let progress = Progress::default();
    progress.stop.store(true, Relaxed);
    assert!(scan(vec![p.clone()], p, false, &progress).is_err());
}
#[test]
fn inaccessible_and_missing() {
    let (_t, p) = temp();
    let blocked = p.join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o000)).unwrap();
    let db = scan_at(&p, false);
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(db.errors > 0 && db.nodes[0].incomplete);
    assert_eq!(scan_at(&p.join("gone"), false).errors, 1);
}
#[test]
fn duplicates_and_mutation() {
    let (_t, p) = temp();
    for (name, data) in [
        ("one", "abcd"),
        ("two", "abcd"),
        ("other", "dcba"),
        (".env", "abcd"),
    ] {
        fs::write(p.join(name), data).unwrap()
    }
    assert!(scan_at(&p, false).groups.is_empty());
    let db = scan_at(&p, true);
    assert_eq!(db.groups.len(), 1);
    assert_eq!(db.groups[0].len(), 2);
    let mut s = Selection::new();
    let a = id(&db, "one");
    let b = id(&db, "two");
    toggle(&db, &mut s, a).unwrap();
    toggle(&db, &mut s, b).unwrap();
    assert!(selects_last_copy(&db, &s, b));
    validate(&db, b, &s).unwrap();
    fs::write(p.join("two"), "gone").unwrap();
    assert!(!identical(&db, a, b, &Progress::default()).unwrap_or(false));
    assert!(validate(&db, a, &s).is_ok());
    fs::write(p.join("two"), "changed length").unwrap();
    assert!(!db.current(b));
    assert!(identical(&db, a, b, &Progress::default()).is_err());
    assert!(validate(&db, a, &s).is_ok());
    assert!(p.join("one").exists());
}
#[test]
fn protected_and_overlap() {
    let (_t, p) = temp();
    let cache = p.join("Library/Caches/test");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("a.tmp"), "abc").unwrap();
    let f = fs::File::open(cache.join("a.tmp")).unwrap();
    f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(100))
        .unwrap();
    let db = scan_at(&p, false);
    let mut s = defaults(&db);
    assert_eq!(s.len(), 1);
    toggle(&db, &mut s, id(&db, "test")).unwrap();
    assert_eq!(s.len(), 1);
    fs::write(cache.join("secret.pem"), "abc").unwrap();
    let db = scan_at(&p, false);
    assert!(!db.allowed(id(&db, "test")));
    for path in [
        ".ssh/a",
        "Library/Keychains/login",
        "Backups.backupdb/a",
        "foo.app/data",
        ".aws/config",
        "project/.env",
    ] {
        assert!(rules::protected(&p.join(path), &p))
    }
}
#[test]
fn dashboard_and_review() {
    let (_t, p) = temp();
    fs::write(p.join("a"), "123").unwrap();
    fs::write(p.join("b"), "123").unwrap();
    let mut app = App {
        db: Arc::new(scan_at(&p, true)),
        ..Default::default()
    };
    let mut term = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    for tab in 0..MENU.len() {
        app.go(tab);
        term.draw(|f| ui::draw(f, &app)).unwrap();
    }
    app.go(6);
    for c in [' ', 'r', 'c'] {
        app.key(event::KeyEvent::new(Char(c), KeyModifiers::NONE));
    }
    assert!(app.confirm);
    app.key(event::KeyEvent::new(Esc, KeyModifiers::NONE));
    assert!(!app.confirm && app.job.is_none());
    assert!(p.join("a").exists() && p.join("b").exists());
}
#[test]
#[ignore = "Uses native Trash only for a new disposable fixture"]
fn native_round_trip() {
    let d = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let p = d.path().canonicalize().unwrap();
    for is_dir in [false, true] {
        let file = p.join(format!("macclean-fixture-{}-{is_dir}", std::process::id()));
        if is_dir {
            fs::create_dir(&file).unwrap()
        } else {
            fs::write(&file, b"sample").unwrap()
        }
        let result = platform::trash(&file).unwrap();
        assert!(!file.exists());
        assert!(result.exists());
        fs::rename(&result, &file).unwrap();
        assert!(file.exists());
    }
}
#[test]
fn changed_folder_and_disconnected_drive() {
    let (_t, p) = temp();
    let dir = p.join("Library/Caches/Example");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("x"), "old").unwrap();
    let db = scan_at(&p, false);
    let mut selected = Selection::new();
    toggle(&db, &mut selected, id(&db, "Example")).unwrap();
    fs::write(dir.join("new"), "new").unwrap();
    assert_eq!(apply(&db, &selected, &Progress::default()).moved, 0);
    assert!(dir.join("new").exists());
    fs::rename(&dir, p.join("away")).unwrap();
    assert_eq!(apply(&db, &selected, &Progress::default()).moved, 0);
}
#[test]
fn large_project_files_cannot_bypass_activity_rules() {
    let (_t, p) = temp();
    let dir = p.join("project/node_modules");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("big"), b"demo").unwrap();
    let mut db = scan_at(&p, false);
    let big = id(&db, "big");
    db.nodes[big].allocated = rules::LARGE;
    rules::classify(&mut db, &Progress::default()).unwrap();
    assert!(db.findings.contains_key(&big));
    assert!(!db.allowed(id(&db, "big")));
    assert!(!db.allowed(id(&db, "node_modules")));
}

#[test]
fn npm_sources_do_not_lock_the_whole_project() {
    let (_t, p) = temp();
    let deps = p.join("node_modules");
    for name in [
        "@mui/system/package.json",
        "@mui/icons-material/PasswordRounded.js",
        "@mui/icons-material/Backup.d.ts",
        "prop-types/lib/ReactPropTypesSecret.js",
        "caniuse-lite/data/features/credential-management.js",
    ] {
        let file = deps.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "fixture").unwrap();
    }
    let db = scan_at(&p, false);
    let modules = id(&db, "node_modules");
    assert!(!db.nodes[modules].unsafe_tree);
    assert!(!db.allowed(modules)); // Missing manifest and lockfile.
    for name in [
        ".env.js",
        ".npmrc",
        "secret.pem",
        "credentials.json",
        "backups/data",
        "private.key",
        ".ssh/id_rsa",
    ] {
        assert!(rules::protected(&deps.join("sample").join(name), &p));
    }
    assert!(rules::protected(&p.join("outside/PasswordRounded.js"), &p));
    assert!(rules::protected(&p.join("system/file.js"), &p));
    fs::write(deps.join("prop-types/.env"), "fixture").unwrap();
    let blocked = scan_at(&p, false);
    assert!(blocked.nodes[id(&blocked, "node_modules")].unsafe_tree);
}

#[test]
fn large_files_use_allocated_bytes_throughout() {
    let (_tmp, p) = temp();
    let sparse = fs::File::create(p.join("sparse")).unwrap();
    sparse.set_len(1024 * rules::LARGE).unwrap();
    for name in ["boundary", "larger"] {
        fs::write(p.join(name), "small").unwrap();
    }
    let mut db = scan_at(&p, false);
    let sparse_id = id(&db, "sparse");
    assert!(db.nodes[sparse_id].size > rules::LARGE && !db.nodes[sparse_id].large());
    // Exercise the exact boundary without allocating hundreds of MiB per test.
    let boundary = id(&db, "boundary");
    let larger = id(&db, "larger");
    db.nodes[boundary].allocated = rules::LARGE;
    db.nodes[larger].allocated = rules::LARGE + 1;
    rules::classify(&mut db, &Progress::default()).unwrap();
    let mut app = App {
        db: Arc::new(db),
        ..Default::default()
    };
    app.go(7);
    assert_eq!(app.rows, vec![larger, boundary]);
    app.folder = app.db.nodes[boundary].parent;
    app.go(8);
    assert_eq!(app.rows, vec![larger, boundary, sparse_id]);
    for item in [boundary, larger] {
        toggle(&app.db, &mut app.selected, item).unwrap();
    }
    app.go(11);
    assert_eq!(app.rows, vec![larger, boundary]);
    assert_eq!(app.bytes, rules::LARGE * 2 + 1);
}

#[test]
fn highlighted_result_shows_why_and_what_to_do() {
    let (_tmp, p) = temp();
    let cache = p.join("Library/Caches");
    for name in ["locked/z/.env", "locked/sample/.npmrc", "eligible/data"] {
        let file = cache.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, b"fixture").unwrap();
    }
    let mut app = App {
        db: Arc::new(scan_at(&p, false)),
        ..Default::default()
    };
    app.go(3);
    let mut term = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut screen = |a: &App| {
        term.draw(|f| ui::draw(f, a)).unwrap();
        term.backend()
            .buffer()
            .content
            .chunks(80)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let locked = screen(&app);
    for text in ["sample/.npmrc", "access tokens", "Space Select for review"] {
        assert!(locked.contains(text), "{locked}")
    }
    app.key(event::KeyEvent::new(Char(' '), KeyModifiers::NONE));
    assert!(app.note.contains("access tokens"));
    let locked_id = app.rows[app.pos];
    validate(&app.db, locked_id, &app.selected).unwrap();
    app.key(event::KeyEvent::new(Down, KeyModifiers::NONE));
    assert!(screen(&app).contains("Space Select for review"));
    app.key(event::KeyEvent::new(Char(' '), KeyModifiers::NONE));
    assert!(screen(&app).contains("Space Deselect"));
}
