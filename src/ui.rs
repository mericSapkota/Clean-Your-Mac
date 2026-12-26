use super::*;
use ratatui::{prelude::*, widgets::*};
const MINT: Color = Color::Cyan;
const DIM: Color = Color::Gray;
const INK: Color = Color::Black;
const PANEL: Color = Color::DarkGray;
const GOLD: Color = Color::Yellow;
fn size(b: u64) -> String {
    let mut v = b as f64;
    for u in ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] {
        if v < 1024. {
            return format!("{v:.1} {u}");
        }
        v /= 1024.
    }
    format!("{v:.1} EiB")
}
fn safe(s: impl ToString) -> String {
    s.to_string()
        .chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}
fn title(s: &str) -> Line<'static> {
    Line::from(s.to_owned().fg(MINT).bold())
}
fn hint(s: &str) -> Line<'static> {
    Line::from(s.to_owned().fg(DIM))
}
fn id_text(a: &App, i: Id) -> String {
    if a.tab == 9 {
        return safe(&a.db.issues[i]);
    }
    let db = &a.db;
    let n = &db.nodes[i];
    let path = db.path(i);
    let mut info = item_reason(db, i, a.detail);
    if let Some(&g) = db.group.get(&i) {
        info.push_str(&format!(" · group {}", g + 1));
    }
    let sizes = if !n.dir && n.allocated != n.size {
        format!("{} on disk · {} logical", size(n.allocated), size(n.size))
    } else {
        format!("{} on disk", size(n.allocated))
    };
    if a.detail {
        format!("{info}\n{sizes}\n{}", safe(path.display()))
    } else {
        format!("{info}\n{sizes}")
    }
}
pub(super) fn item_reason(db: &Index, i: Id, full: bool) -> String {
    let path = db.path(i);
    let n = &db.nodes[i];
    let finding = db.findings.get(&i);
    let info = if n.protected || n.first_blocker.is_some() {
        let blocker = if n.protected {
            i
        } else {
            n.first_blocker.unwrap().get()
        };
        let blocked_path = db.path(blocker);
        let node = &db.nodes[blocker];
        let rule = if node.other_owner {
            "Owned by another user".to_owned()
        } else if node.hard_link {
            "Hard-linked file".to_owned()
        } else if node.parent == ROOT {
            "Scan root".to_owned()
        } else {
            format!(
                "{}",
                rules::protection_reason(&blocked_path, &db.home).unwrap_or("Protected location")
            )
        };
        let relative = blocked_path
            .strip_prefix(&path)
            .ok()
            .filter(|p| !p.as_os_str().is_empty());
        let name = if full {
            Some(blocked_path.as_path())
        } else {
            relative
        };
        match name {
            Some(name) => format!("Caution · {rule}\n{}", safe(name.display())),
            None => format!("Caution · {rule}"),
        }
    } else if n.incomplete {
        "Caution · incomplete scan".into()
    } else if n.managed {
        "Caution · managed by project dependencies".into()
    } else if let Some(f) = finding {
        if db.allowed(i) {
            f.reason.clone()
        } else {
            format!("Caution · {}", f.reason)
        }
    } else {
        "Manual selection · check the contents".into()
    };
    info
}
fn overview(f: &mut Frame, a: &App, area: Rect) {
    let db = &a.db;
    let mut lines = vec![title("STORAGE  /  Macintosh")];
    if let Some(d) = a.drives.first() {
        let used = d.total.saturating_sub(d.free);
        let ratio = used as f64 / d.total.max(1) as f64;
        let width = area.width.saturating_sub(7) as usize;
        let fill = (width as f64 * ratio) as usize;
        lines.push(Line::from(vec![
            "━".repeat(fill).fg(MINT),
            "━".repeat(width - fill).fg(Color::DarkGray),
            format!(" {:>3.0}%", ratio * 100.).bold(),
        ]));
        lines.push(hint(&format!(
            "{} available  /  {} capacity",
            size(d.free),
            size(d.total)
        )));
    }
    lines.push(hint(&format!(
        "{} drive(s) selected   [v] Manage",
        a.drives.iter().filter(|d| d.selected).count()
    )));
    lines.push(Line::default());
    if let Some(job) = &a.job {
        let p = &a.progress;
        let name = match job {
            Job::Trash(_) => "Moving to Trash",
            _ if p.stop.load(Relaxed) => "Cancelling…",
            _ => [
                "Reading folders",
                "Checking activity",
                "Verifying duplicates",
            ][p.phase.load(Relaxed)],
        };
        lines.push(title(name));
        lines.push(Line::from(format!(
            "{} files   ·   {} checked",
            p.files.load(Relaxed),
            p.checked.load(Relaxed)
        )));
        if matches!(job, Job::Scan(_)) {
            lines.push(hint("Esc  Cancel scan"))
        }
    } else if a.tab == 1 || a.tab == 2 || db.nodes.is_empty() {
        lines.extend([
            title("S   Smart Scan"),
            hint("Caches, projects, app data and large files."),
            Line::default(),
            title("D   Deep Scan"),
            hint("Smart Scan plus byte-verified duplicates."),
            hint("Reads file contents and takes longer."),
            Line::default(),
            Line::from("Both scans are read-only.".fg(GOLD)),
        ]);
    } else {
        lines.push(title(if db.deep { "DEEP SCAN" } else { "SMART SCAN" }));
        lines.push(hint(&format!(
            "{} entries   ·   {} logical",
            db.nodes.len() - 1,
            size(db.nodes[0].size)
        )));
        if db.errors > 0 {
            lines.push(Line::from(
                format!("Incomplete · {} skipped (see Skipped paths)", db.errors).fg(GOLD),
            ))
        }
        for (kind, label) in [
            (Kind::Junk, "Caches & logs"),
            (Kind::Developer, "Developer"),
            (Kind::Leftovers, "App leftovers"),
            (Kind::Large, "Large files"),
        ] {
            let count = db
                .findings
                .iter()
                .filter(|&(&i, f)| {
                    if kind == Kind::Large {
                        db.nodes[i].large()
                    } else {
                        f.kind == kind
                    }
                })
                .count();
            lines.push(Line::from(format!("{label:<21}{count:>8}")))
        }
        lines.push(hint(&if db.deep {
            format!("{} duplicate groups", db.groups.len())
        } else {
            "Deep Scan checks for duplicates".into()
        }));
        lines.push(Line::default());
        lines.push(title("R   Review selected items"));
    }
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area)
}
fn result_name(a: &App, id: Id, width: usize) -> String {
    let node = &a.db.nodes[id];
    let mut label = safe(node.name.to_string_lossy());
    if node.dir && !label.ends_with('/') {
        label.push('/');
    }
    // Explorer already shows the current folder, except a project dependency
    // row is easier to recognize with the project name beside it.
    if node.parent == ROOT || (a.tab == 8 && node.name != "node_modules") {
        return label;
    }
    for parent in a.db.ancestors(node.parent).take(2) {
        if parent == ROOT {
            break;
        }
        let Some(name) = std::path::Path::new(&a.db.nodes[parent].name).file_name() else {
            break;
        };
        let directory = safe(name.to_string_lossy());
        let expanded = format!("{directory}/{label}");
        if Line::raw(expanded.as_str()).width() <= width {
            label = expanded;
        } else {
            // Keep the nearest project and leaf visible in narrow terminals.
            let available = width.saturating_sub(Line::raw(label.as_str()).width() + 2);
            if available > 0 {
                let mut end = 0;
                for (index, ch) in directory.char_indices() {
                    let next = index + ch.len_utf8();
                    if Line::raw(&directory[..next]).width() > available {
                        break;
                    }
                    end = next;
                }
                if end > 0 {
                    label = format!("{}…/{label}", &directory[..end]);
                }
            }
            break;
        }
    }
    label
}
fn results(f: &mut Frame, a: &App, area: Rect) {
    let [head, list, bottom] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(2),
        Constraint::Length(6),
    ])
    .areas(area);
    let heading = if let Some(r) = &a.report {
        format!(
            "{} moved ({} on disk) · {} skipped",
            r.moved,
            size(r.bytes),
            r.lines.len() - r.moved
        )
    } else if a.tab == 9 && a.db.errors > a.rows.len() {
        format!("First {} of {} skipped paths", a.rows.len(), a.db.errors)
    } else if a.tab == 8 {
        format!(
            "{} · {}",
            a.len(),
            if a.folder == 0 {
                "Drives".into()
            } else {
                safe(a.db.path(a.folder).display())
            }
        )
    } else {
        format!("{}   /   {} items", MENU[a.tab], a.len())
    };
    let mut headings = vec![title(&heading)];
    if a.on_disk_column() {
        headings.push(hint("        On disk  Name"));
    }
    f.render_widget(Paragraph::new(headings), head);
    let first = (a.pos + 1).saturating_sub(list.height as usize);
    let mut detail = String::new();
    let mut lines = vec![];
    for k in first..a.len().min(first + list.height as usize) {
        let row = if let Some(r) = &a.report {
            detail =
                "Space is reclaimed after you empty Trash. Use Finder to restore items.".into();
            safe(&r.lines[k])
        } else {
            let i = a.rows[k];
            if a.tab == 10 {
                let d = &a.drives[i];
                if k == a.pos {
                    detail = format!("{} free · {}", size(d.free), safe(d.path.display()))
                }
                format!(
                    "[{}] {}",
                    if d.selected { "x" } else { " " },
                    safe(d.path.display())
                )
            } else if a.tab == 9 {
                if k == a.pos {
                    detail = id_text(a, i)
                }
                safe(&a.db.issues[i])
            } else {
                let n = &a.db.nodes[i];
                let mark = if a.selected.contains(&i) {
                    "[x]"
                } else if covered(&a.db, &a.selected, i) {
                    "[+]"
                } else if n.parent != ROOT {
                    "[ ]"
                } else {
                    " · "
                };
                if k == a.pos {
                    detail = id_text(a, i)
                }
                let group = if a.tab == 6 {
                    format!("#{} ", a.db.group[&i] + 1)
                } else {
                    String::new()
                };
                let bytes = if a.on_disk_column() {
                    n.allocated
                } else {
                    n.size
                };
                let prefix = format!("{mark} {:>11}  {group}", size(bytes));
                let available =
                    usize::from(list.width).saturating_sub(Line::raw(prefix.as_str()).width());
                format!("{prefix}{}", result_name(a, i, available))
            }
        };
        lines.push(Line::from(row).style(if k == a.pos && a.focus {
            Style::new().fg(INK).bg(MINT).bold()
        } else if k == a.pos {
            Style::new().bg(PANEL)
        } else {
            Style::new()
        }));
    }
    if lines.is_empty() {
        lines.push(hint(if a.tab == 6 && !a.db.deep {
            "Run Deep Scan to verify duplicates."
        } else if a.db.nodes.is_empty() && a.tab != 10 {
            "Start a scan with S or D."
        } else {
            "No items here."
        }))
    }
    f.render_widget(Paragraph::new(lines), list);
    let [description, actions] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(bottom);
    if a.report.is_none()
        && matches!(a.tab, 3..=8 | 11)
        && let Some(&i) = a.rows.get(a.pos)
    {
        let action = if !a.focus {
            "Enter Focus results"
        } else if a.selected.contains(&i) {
            "Space Deselect   I Inspect"
        } else if a.db.nodes[i].parent == ROOT {
            "Enter Open volume"
        } else if covered(&a.db, &a.selected, i) {
            "Included in selected folder   I Inspect"
        } else {
            "Space Select for review   I Inspect"
        };
        f.render_widget(Paragraph::new(action).fg(MINT), actions);
    }
    f.render_widget(
        Paragraph::new(detail)
            .fg(DIM)
            .wrap(Wrap { trim: false })
            .block(Block::new().borders(Borders::TOP).fg(DIM)),
        description,
    );
}
pub fn draw(f: &mut Frame, a: &App) {
    let all = f.area();
    f.render_widget(Block::new().bg(INK).fg(Color::White), all);
    if all.width < 68 || all.height < 20 {
        f.render_widget(
            Paragraph::new("Resize to 68 × 20 or larger · q to exit"),
            all,
        );
        return;
    }
    let [header, body, status, keys] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(all.inner(Margin::new(1, 1)));
    f.render_widget(
        Paragraph::new(Line::from(vec![
            " macclean ".bg(MINT).fg(INK).bold(),
            "   STORAGE  /  ".fg(DIM),
            format!(
                "{} selected  ·  {} on disk",
                a.selected.len(),
                size(a.bytes)
            )
            .bold(),
        ])),
        header,
    );
    let [sidebar, area] =
        Layout::horizontal([Constraint::Length(19), Constraint::Min(1)]).areas(body);
    let mut nav = vec![];
    for (i, label) in MENU.iter().enumerate() {
        if matches!(i, 3 | 9 | 11) {
            nav.push(Line::default())
        }
        nav.push(
            Line::from(format!(
                " {} {label:<15}",
                if i == a.tab { "›" } else { " " }
            ))
            .style(if a.tab == i {
                Style::new().fg(MINT).bg(PANEL).bold()
            } else {
                Style::new().fg(DIM)
            }),
        );
    }
    f.render_widget(Paragraph::new(nav), sidebar);
    let area = area.inner(Margin::new(1, 0));
    if a.report.is_some() || a.tab >= 3 && a.job.is_none() {
        results(f, a, area)
    } else {
        overview(f, a, area)
    }
    let msg = if !a.note.is_empty() {
        safe(&a.note)
    } else if a.typing || !a.filter.is_empty() {
        format!("/{}  ·  Esc clears", safe(&a.filter))
    } else if a.tab == 4 {
        "B  Docker usage    I  Inspect".into()
    } else if a.tab == 11 {
        "C  Confirm Trash    X  Clear all    I  Inspect".into()
    } else if a.tab == 8 {
        "Enter  Open    Backspace  Parent    I  Inspect".into()
    } else {
        "".into()
    };
    f.render_widget(Paragraph::new(msg).fg(GOLD), status);
    f.render_widget(
        Paragraph::new(if a.report.is_some() {
            "↑↓ Scroll   Enter Return"
        } else if a.focus && a.tab == 10 {
            "↑↓ Move   Space Toggle drive   Esc Menu"
        } else if a.focus {
            "↑↓ Move   / Filter   Esc Menu   R Review   ? Help"
        } else {
            "↑↓ Menu   Enter Open   S Smart   D Deep   R Review   ? Help   Q Quit"
        })
        .fg(DIM),
        keys,
    );
    let popup = if let Some(text) = &a.docker_text {
        Some((
            " Docker Desktop · read only ",
            text.lines().map(safe).collect::<Vec<_>>().join("\n"),
        ))
    } else if a.confirm {
        Some((
            " Confirm cleanup ",
            format!(
                "Move {} selected items ({} on disk) to Trash?\n\nNo space is freed until you empty Trash.\n\nShift+Y  Move to Trash     Any other key  Cancel",
                a.selected.len(),
                size(a.bytes)
            ),
        ))
    } else if a.help {
        Some((" Keyboard ", "S / D    Smart / Deep Scan      V    Drives\n↑↓ j/k    Navigate               H    Dashboard\nEnter    Open or inspect        I    Details\nSpace    Toggle selection       O    Reverse order\n/        Filter paths          Esc   Back or cancel\nR        Review selection       X    Clear in review\nC        Confirm in review      Q    Quit\n\n[x] Selected   [ ] Available   [+] Included in folder\nExplorer, Large files and Review show on-disk size. Categories may overlap.\nPress any key to return.".into()))
    } else if a.detail {
        a.rows
            .get(a.pos)
            .map(|&i| (" Inspect · ↑↓ scroll ", id_text(a, i)))
    } else {
        None
    };
    if let Some((label, text)) = popup {
        let r = all.inner(Margin::new(4, 2));
        f.render_widget(ratatui::widgets::Clear, r);
        f.render_widget(
            Paragraph::new(text)
                .block(
                    Block::bordered()
                        .title(label)
                        .border_style(Style::new().fg(MINT))
                        .padding(Padding::uniform(1)),
                )
                .wrap(Wrap { trim: false })
                .scroll((a.offset, 0))
                .bg(PANEL)
                .fg(Color::White),
            r,
        )
    }
}
