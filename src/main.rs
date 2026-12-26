mod clean;
mod platform;
mod rules;
mod scan;
#[cfg(test)]
mod tests;
mod ui;
use clean::*;
use crossterm::{
    cursor,
    event::{self, Event, KeyCode::*, KeyEventKind, KeyModifiers},
    execute,
    terminal::*,
};
use ratatui::{Terminal, backend::CrosstermBackend};
use rules::Kind;
use scan::*;
use std::{
    io::{self, IsTerminal, stdout},
    sync::{Arc, atomic::Ordering::Relaxed},
    thread::{self, JoinHandle},
    time::Duration,
};
const MENU: [&str; 12] = [
    "Dashboard",
    "Smart Scan",
    "Deep Scan",
    "Caches & logs",
    "Developer",
    "App leftovers",
    "Duplicates",
    "Large files",
    "Disk explorer",
    "Skipped paths",
    "Drives",
    "Review",
];
enum Job {
    Scan(JoinHandle<io::Result<Index>>),
    Trash(JoinHandle<Report>),
}
#[derive(Default)]
struct App {
    drives: Vec<platform::Drive>,
    tab: usize,
    focus: bool,
    pos: usize,
    folder: Id,
    rows: Vec<Id>,
    db: Arc<Index>,
    selected: Selection,
    bytes: u64,
    progress: Arc<Progress>,
    job: Option<Job>,
    note: String,
    confirm: bool,
    help: bool,
    docker: Option<JoinHandle<String>>,
    docker_text: Option<String>,
    report: Option<Report>,
    filter: String,
    typing: bool,
    detail: bool,
    offset: u16,
    ascending: bool,
}
impl App {
    fn start(&mut self, deep: bool) {
        if self.job.is_some() {
            return;
        }
        let roots: Vec<_> = self
            .drives
            .iter()
            .filter(|d| d.selected)
            .map(|d| d.path.clone())
            .collect();
        if roots.is_empty() {
            self.note = "No mounted drive available".into();
            return;
        }
        let Some(home) = std::env::home_dir()
            .and_then(|p| p.canonicalize().ok())
            .filter(|p| p.parent() == Some(std::path::Path::new("/Users")))
        else {
            self.note = "A local macOS user home is required".into();
            return;
        };
        self.filter.clear();
        self.progress = Arc::default();
        let p = self.progress.clone();
        self.job = Some(Job::Scan(thread::spawn(move || {
            scan(roots, home, deep, &p)
        })));
        self.note.clear();
        self.tab = if deep { 2 } else { 1 };
        self.focus = false;
    }
    fn tick(&mut self) {
        if self.docker.as_ref().is_some_and(|j| j.is_finished()) {
            let result = self
                .docker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| "Docker query failed".into());
            if self.docker_text.is_some() {
                self.docker_text = Some(result)
            }
        }
        match self.job.as_ref() {
            Some(Job::Scan(j)) if j.is_finished() => {
                let Some(Job::Scan(j)) = self.job.take() else {
                    return;
                };
                match j.join() {
                    Ok(Ok(db)) => {
                        self.db = Arc::new(db);
                        self.selected = defaults(&self.db);
                        self.folder = 0;
                        self.go(0);
                        self.note = "Scan finished · inspect categories or press R to review".into()
                    }
                    _ => {
                        self.go(0);
                        self.note = "Scan stopped · previous results unchanged".into()
                    }
                }
            }
            Some(Job::Trash(j)) if j.is_finished() => {
                let Some(Job::Trash(j)) = self.job.take() else {
                    return;
                };
                self.report = Some(j.join().unwrap_or_else(|_| Report {
                    lines: vec!["Cleanup interrupted. Check Trash.".into()],
                    ..Default::default()
                }));
                self.db = Arc::default();
                self.selected.clear();
                self.folder = 0;
                self.drives = platform::drives();
                self.go(0);
            }
            _ => {}
        }
    }
    fn go(&mut self, tab: usize) {
        self.tab = tab;
        self.focus = tab >= 3;
        self.pos = 0;
        self.filter.clear();
        self.note.clear();
        self.rebuild()
    }
    fn on_disk_column(&self) -> bool {
        matches!(self.tab, 7 | 8 | 11)
    }
    fn rebuild(&mut self) {
        let on_disk = self.on_disk_column();
        let db = &self.db;
        self.bytes = self.selected.iter().map(|&i| db.nodes[i].allocated).sum();
        self.rows = match self.tab {
            3..=7 => db
                .findings
                .iter()
                .filter(|&(&i, f)| match self.tab {
                    3 => f.kind == Kind::Junk,
                    4 => f.kind == Kind::Developer,
                    5 => f.kind == Kind::Leftovers,
                    6 => db.group.contains_key(&i),
                    _ => db.nodes[i].large(),
                })
                .map(|(&i, _)| i)
                .collect(),
            8 => db
                .nodes
                .get(self.folder)
                .map(|n| n.children.clone().collect())
                .unwrap_or_default(),
            9 => (0..db.issues.len()).collect(),
            10 => (0..self.drives.len()).collect(),
            11 => self.selected.iter().copied().collect(),
            _ => vec![],
        };
        if matches!(self.tab, 3..=8 | 11) {
            if !self.filter.is_empty() {
                let q = self.filter.to_lowercase();
                self.rows
                    .retain(|&i| db.path(i).to_string_lossy().to_lowercase().contains(&q));
            }
            self.rows.sort_unstable_by_key(|&i| {
                (
                    std::cmp::Reverse(if on_disk {
                        db.nodes[i].allocated
                    } else {
                        db.nodes[i].size
                    }),
                    if self.tab == 6 {
                        db.group.get(&i).copied()
                    } else {
                        None
                    },
                    i,
                )
            });
            if self.ascending {
                self.rows.reverse()
            }
        }
        self.pos = self.pos.min(self.rows.len().saturating_sub(1));
    }
    fn len(&self) -> usize {
        self.report
            .as_ref()
            .map_or(self.rows.len(), |r| r.lines.len())
    }
    fn step(&mut self, delta: isize) {
        if self.focus || self.report.is_some() {
            self.pos = self
                .pos
                .saturating_add_signed(delta)
                .min(self.len().saturating_sub(1))
        } else {
            self.go(self.tab.saturating_add_signed(delta).min(MENU.len() - 1));
            self.focus = false
        }
    }
    fn key(&mut self, k: event::KeyEvent) -> bool {
        let code = k.code;
        let ctrl_c = code == Char('c') && k.modifiers.contains(KeyModifiers::CONTROL);
        if matches!(self.job, Some(Job::Trash(_))) {
            return false;
        }
        if self.confirm {
            self.confirm = false;
            if code == Char('Y') {
                let db = self.db.clone();
                let s = self.selected.clone();
                self.progress = Arc::default();
                let p = self.progress.clone();
                self.job = Some(Job::Trash(thread::spawn(move || apply(&db, &s, &p))));
            }
            return false;
        }
        if self.typing {
            match code {
                Esc => {
                    self.filter.clear();
                    self.typing = false
                }
                Enter => self.typing = false,
                Backspace => {
                    self.filter.pop();
                }
                Char(c) => self.filter.push(c),
                _ => {}
            }
            self.pos = 0;
            self.rebuild();
            return false;
        }
        if self.docker_text.is_some() {
            self.docker_text = None;
            return false;
        }
        if self.help {
            self.help = false;
            return false;
        }
        if self.detail {
            match code {
                Up => self.offset = self.offset.saturating_sub(1),
                Down => self.offset = self.offset.saturating_add(1),
                _ => self.detail = false,
            }
            return false;
        }
        if code == Char('q') || ctrl_c {
            self.progress.stop.store(true, Relaxed);
            return true;
        }
        if self.report.is_some() {
            match code {
                Up => self.step(-1),
                Down => self.step(1),
                PageDown => self.step(10),
                PageUp => self.step(-10),
                Esc | Enter => {
                    self.report = None;
                    self.pos = 0
                }
                _ => {}
            }
            return false;
        }
        if self.job.is_some() {
            if code == Esc {
                self.progress.stop.store(true, Relaxed)
            }
            return false;
        }
        self.note.clear();
        match code {
            Char('?') => self.help = true,
            Char('b') if self.tab == 4 => {
                if self.docker.is_none() {
                    self.docker = Some(thread::spawn(platform::docker_usage));
                }
                self.docker_text = Some("Querying local Docker Desktop…".into());
                self.offset = 0;
            }
            Char('s') => self.start(false),
            Char('d') => self.start(true),
            Char('r') => self.go(11),
            Char('v') => self.go(10),
            Char('h') => self.go(0),
            Up | Char('k') => self.step(-1),
            Down | Char('j') => self.step(1),
            PageDown => self.step(10),
            PageUp => self.step(-10),
            Tab | Right | Enter if !self.focus => match self.tab {
                1 => self.start(false),
                2 => self.start(true),
                0 => self.go(1),
                _ => self.focus = true,
            },
            Left | Esc | Tab => {
                if !self.filter.is_empty() {
                    self.filter.clear();
                    self.rebuild()
                } else {
                    self.focus = false
                }
            }
            Backspace if self.tab == 8 && self.folder != 0 => {
                let old = self.folder;
                self.folder = self.db.nodes[old].parent;
                self.go(8);
                self.pos = self.rows.iter().position(|&i| i == old).unwrap_or_default()
            }
            Char('/') if matches!(self.tab, 3..=8 | 11) => {
                self.focus = true;
                self.typing = true
            }
            Char('o') => {
                self.ascending = !self.ascending;
                self.rebuild()
            }
            Char('x') if self.tab == 11 => {
                self.selected.clear();
                self.rebuild()
            }
            Char('c') if self.tab == 11 && !self.selected.is_empty() && self.filter.is_empty() => {
                self.confirm = true
            }
            Char(' ') | Enter | Char('i') | Right if self.focus && self.pos < self.rows.len() => {
                let i = self.rows[self.pos];
                if self.tab == 10 {
                    if self.drives[i].path != std::path::Path::new("/") {
                        self.drives[i].selected = !self.drives[i].selected;
                        self.note = "Drive selection applies to the next scan".into()
                    }
                } else if self.tab == 9 {
                    self.detail = true;
                    self.offset = 0
                } else if code == Char(' ') {
                    match toggle(&self.db, &mut self.selected, i) {
                        Err(reason) => self.note = reason,
                        Ok(()) if self.selected.contains(&i) => {
                            let reason = ui::item_reason(&self.db, i, false);
                            self.note = if selects_last_copy(&self.db, &self.selected, i) {
                                "Warning: all verified copies selected for Trash".into()
                            } else {
                                format!(
                                    "Warning · selected for Trash · {}",
                                    reason.replace('\n', " · ")
                                )
                            };
                        }
                        Ok(()) => {}
                    }
                    self.rebuild();
                } else if self.tab == 8 && self.db.nodes[i].dir && code != Char('i') {
                    self.folder = i;
                    self.go(8)
                } else {
                    self.detail = true;
                    self.offset = 0
                }
            }
            _ => {}
        }
        false
    }
}
struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen, cursor::Show);
    }
}
fn main() -> io::Result<()> {
    if !stdout().is_terminal() || !io::stdin().is_terminal() {
        return Err(io::Error::other("Run macclean in an interactive terminal"));
    }
    if unsafe { libc::geteuid() == 0 } {
        return Err(io::Error::other("Run as your own user without sudo"));
    }
    let mut app = App {
        drives: platform::drives(),
        ..Default::default()
    };
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(6)
        .build_global();
    enable_raw_mode()?;
    let _restore = Restore;
    execute!(stdout(), EnterAlternateScreen)?;
    let mut term = Terminal::new(CrosstermBackend::new(stdout()))?;
    loop {
        app.tick();
        term.draw(|f| ui::draw(f, &app))?;
        if event::poll(Duration::from_millis(if app.job.is_some() {
            100
        } else {
            600
        }))? && let Event::Key(k) = event::read()?
            && k.kind != KeyEventKind::Release
            && app.key(k)
        {
            break;
        }
    }
    Ok(())
}
