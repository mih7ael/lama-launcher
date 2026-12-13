//! Shared companion-app coordinator.
//!
//! Every companion app started for a game session, a profile started on its own or the
//! "Start apps" button goes through one `AppRegistry`, so:
//! - an app is never started twice, whoever asks for it;
//! - LAMA knows which apps it started and which were already running;
//! - an app is only closed when the last configuration using it ends and that
//!   configuration asked for cleanup (and the app isn't marked to stay open).
//!   That includes an app that was already running before LAMA asked for it:
//!   the user put it in the list and turned closing on.
//!
//! Processes are identified by pid plus creation time (pids are reused), and
//! the processes an app spawned are found through the parent chain, not by
//! name. The registry is plain data behind a mutex: it does no background
//! work and costs nothing while idle.

use super::{companion_pids, find_running_companion, process, validate, StepResult};
use crate::models::Companion;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// Who asked for an app.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum Requester {
    /// A game session (game id).
    Game(i64),
    /// A profile started on its own from the Profiles page (profile id).
    Profile(i64),
}

struct Holder {
    requester: Requester,
    /// Close the app when this requester releases it last.
    close_on_release: bool,
}

struct Entry {
    name: String,
    exe: String,
    companion: Companion,
    pid: u32,
    /// Creation time of `pid` when it was recorded.
    created: Option<u64>,
    started_by_lama: bool,
    holders: Vec<Holder>,
}

impl Entry {
    fn same_app(&self, c: &Companion) -> bool {
        process::same_path(Path::new(&self.exe), Path::new(c.exe_path.trim()))
    }

    /// The recorded process is still the one we recorded.
    fn pid_is_ours(&self) -> bool {
        self.created.is_some() && process::creation_time(self.pid) == self.created
    }

    fn is_running(&self, procs: &[process::ProcInfo]) -> bool {
        self.pid_is_ours() || !owned_tree(self, procs).is_empty() || find_running_companion(&self.companion, procs).is_some()
    }
}

/// An app LAMA is tracking, for display.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TrackedApp {
    pub name: String,
    pub started_by_lama: bool,
    pub running: bool,
    pub requested_by: Vec<Requester>,
}

#[derive(Default)]
pub struct AppRegistry {
    entries: Mutex<Vec<Entry>>,
}

/// Outcome of asking for an app.
pub struct Acquired {
    pub result: StepResult,
    pub message: Option<String>,
    /// Technical detail for diagnostics.
    pub detail: Option<String>,
}

impl AppRegistry {
    /// Make sure `c` is running for `requester`: reuse a tracked or already
    /// running instance, otherwise start it. The configured delay is waited
    /// before checking, outside the lock.
    pub fn acquire(&self, requester: Requester, c: &Companion, close_on_release: bool) -> Acquired {
        let exe = match validate::executable(&c.exe_path) {
            Ok(p) => p,
            Err(e) => return failed(e.0, Some(c.exe_path.clone())),
        };
        let args = match validate::split_args(&c.args) {
            Ok(a) => a,
            Err(e) => return failed(e.0, Some(c.args.clone())),
        };
        let cwd = match validate::working_dir(c.working_dir.as_deref(), &exe) {
            Ok(d) => d,
            Err(e) => return failed(e.0, c.working_dir.clone()),
        };
        if c.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(c.delay_ms.min(600_000) as u64));
        }

        // Held while checking and starting, so two sessions asking for the
        // same app at the same moment cannot both start it.
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let procs = process::list();
        entries.retain(|e| e.is_running(&procs));

        if let Some(e) = entries.iter_mut().find(|e| e.same_app(c)) {
            if !e.holders.iter().any(|h| h.requester == requester) {
                e.holders.push(Holder { requester, close_on_release });
            }
            let message = if e.started_by_lama { "Already started by LAMA" } else { "Already running" };
            return Acquired { result: StepResult::AlreadyRunning, message: Some(message.into()), detail: Some(format!("pid {}", e.pid)) };
        }

        if let Some(pid) = find_running_companion(c, &procs) {
            entries.push(Entry {
                name: c.name.clone(),
                exe: c.exe_path.trim().to_string(),
                companion: c.clone(),
                pid,
                created: process::creation_time(pid),
                started_by_lama: false,
                holders: vec![Holder { requester, close_on_release }],
            });
            return Acquired { result: StepResult::AlreadyRunning, message: Some("Already running".into()), detail: Some(format!("pid {pid}, started before LAMA asked for it")) };
        }

        match process::spawn(&exe, &args, &cwd, &[]) {
            Ok(pid) => {
                entries.push(Entry {
                    name: c.name.clone(),
                    exe: c.exe_path.trim().to_string(),
                    companion: c.clone(),
                    pid,
                    created: process::creation_time(pid),
                    started_by_lama: true,
                    holders: vec![Holder { requester, close_on_release }],
                });
                Acquired { result: StepResult::Started, message: None, detail: Some(format!("pid {pid}, {}", exe.display())) }
            }
            Err(e) => failed(tr!("Could not start: {e}", e = e), Some(exe.display().to_string())),
        }
    }

    /// `requester` no longer needs its apps. Apps nobody else uses stop being
    /// tracked; they are closed when the last holder asked for that and
    /// `allow_close` is set. Returns the names of closed apps.
    pub fn release(&self, requester: Requester, allow_close: bool) -> Vec<String> {
        let mut to_close: Vec<Entry> = Vec::new();
        {
            let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let mut keep = Vec::with_capacity(entries.len());
            for mut e in entries.drain(..) {
                let Some(i) = e.holders.iter().position(|h| h.requester == requester) else {
                    keep.push(e);
                    continue;
                };
                let holder = e.holders.remove(i);
                if !e.holders.is_empty() {
                    keep.push(e);
                } else if allow_close && holder.close_on_release {
                    to_close.push(e);
                }
            }
            *entries = keep;
        }
        if to_close.is_empty() {
            return Vec::new();
        }
        let procs = process::list();
        let mut closed = Vec::new();
        let mut targets = Vec::new();
        for e in &to_close {
            let tree = if e.started_by_lama { owned_tree(e, &procs) } else { running_tree(e, &procs) };
            if !tree.is_empty() {
                closed.push(e.name.clone());
                targets.extend(tree);
            }
        }
        // All apps at once, not one after another.
        process::close_all(&targets, Duration::from_millis(1500), Duration::from_secs(6));
        closed
    }

    /// Is this app held by anyone other than `requester`?
    #[cfg(test)]
    pub fn held_by_others(&self, requester: Requester, c: &Companion) -> bool {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.iter().any(|e| e.same_app(c) && e.holders.iter().any(|h| h.requester != requester))
    }

    pub fn snapshot(&self) -> Vec<TrackedApp> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.is_empty() {
            return Vec::new();
        }
        let procs = process::list();
        entries
            .iter()
            .map(|e| TrackedApp {
                name: e.name.clone(),
                started_by_lama: e.started_by_lama,
                running: e.is_running(&procs),
                requested_by: e.holders.iter().map(|h| h.requester).collect(),
            })
            .collect()
    }
}

/// An app that was already running: every process of it (matched by path, see
/// `companion_pids`) plus what they spawned. Top processes come first, so the
/// app gets to close its own helpers before anything is ended.
fn running_tree(e: &Entry, procs: &[process::ProcInfo]) -> Vec<u32> {
    let pids = companion_pids(&e.companion, procs);
    let parent_of = |pid: u32| procs.iter().find(|p| p.pid == pid).map(|p| p.parent);
    let mut roots: Vec<u32> = pids.iter().copied().filter(|p| parent_of(*p).is_none_or(|par| !pids.contains(&par))).collect();
    roots.sort_unstable();
    let mut out: Vec<u32> = Vec::new();
    for root in roots {
        let tree = Entry {
            name: String::new(),
            exe: String::new(),
            companion: e.companion.clone(),
            pid: root,
            created: process::creation_time(root),
            started_by_lama: true,
            holders: Vec::new(),
        };
        for pid in owned_tree(&tree, procs) {
            if !out.contains(&pid) {
                out.push(pid);
            }
        }
    }
    out
}

fn failed(message: String, detail: Option<String>) -> Acquired {
    Acquired { result: StepResult::Failed, message: Some(message), detail }
}

/// The processes that belong to an app LAMA started: the started process if
/// it is still the same one, plus everything it spawned (transitively), e.g.
/// Discord's Update.exe -> Discord.exe. Children are matched by parent pid and
/// must have been created after their parent, which rules out pid reuse.
fn owned_tree(e: &Entry, procs: &[process::ProcInfo]) -> Vec<u32> {
    let Some(root_created) = e.created else { return Vec::new() };
    let root_alive_and_ours = e.pid_is_ours();
    // If the root pid now belongs to another process, only its children that
    // were created before that process started can be ours.
    let reused_since = if root_alive_and_ours { None } else { process::creation_time(e.pid) };

    let mut found: Vec<(u32, u64)> = Vec::new();
    if root_alive_and_ours {
        found.push((e.pid, root_created));
    }
    let mut frontier: Vec<(u32, u64)> = vec![(e.pid, root_created)];
    let mut seen: HashSet<u32> = HashSet::from([e.pid]);
    while let Some((parent, parent_created)) = frontier.pop() {
        for p in procs.iter().filter(|p| p.parent == parent) {
            if seen.contains(&p.pid) {
                continue;
            }
            let Some(created) = process::creation_time(p.pid) else { continue };
            if created < parent_created {
                continue;
            }
            if parent == e.pid {
                if let Some(reused) = reused_since {
                    if created >= reused {
                        continue;
                    }
                }
            }
            seen.insert(p.pid);
            found.push((p.pid, created));
            frontier.push((p.pid, created));
        }
    }
    found.into_iter().map(|(pid, _)| pid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_app(name: &str) -> (tempfile::TempDir, Companion) {
        let d = tempfile::tempdir().unwrap();
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let target = d.path().join(name);
        std::fs::copy(format!("{root}\\System32\\PING.EXE"), &target).unwrap();
        let c = Companion {
            id: Some(1),
            name: name.into(),
            exe_path: target.to_string_lossy().to_string(),
            args: "-n 60 127.0.0.1".into(),
            working_dir: None,
            enabled: true,
            delay_ms: 0,
            keep_open: false,
            detect_name: None,
        };
        (d, c)
    }

    fn count(name: &str) -> usize {
        process::list().iter().filter(|p| p.name.eq_ignore_ascii_case(name)).count()
    }

    #[test]
    fn shared_app_starts_once_and_closes_after_last_user() {
        let reg = AppRegistry::default();
        let (_d, app) = fake_app("shared_reg_app.exe");
        let a = reg.acquire(Requester::Game(1), &app, true);
        assert_eq!(a.result, StepResult::Started);
        let b = reg.acquire(Requester::Profile(7), &app, true);
        assert_eq!(b.result, StepResult::AlreadyRunning);
        assert_eq!(count("shared_reg_app.exe"), 1);
        assert!(reg.held_by_others(Requester::Game(1), &app));

        // The game ends first: the running profile still uses the app.
        assert!(reg.release(Requester::Game(1), true).is_empty());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count("shared_reg_app.exe"), 1);
        // The profile is stopped: LAMA started it and cleanup was requested.
        assert_eq!(reg.release(Requester::Profile(7), true), vec!["shared_reg_app.exe".to_string()]);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count("shared_reg_app.exe"), 0);
        assert!(reg.snapshot().is_empty());
    }

    #[test]
    fn app_running_before_is_closed_when_asked() {
        let reg = AppRegistry::default();
        let (_d, app) = fake_app("preexisting_reg_app.exe");
        let pid = process::spawn(Path::new(&app.exe_path), &["-n".into(), "60".into(), "127.0.0.1".into()], _d.path(), &[]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let a = reg.acquire(Requester::Game(2), &app, true);
        assert_eq!(a.result, StepResult::AlreadyRunning);
        let snap = reg.snapshot();
        assert_eq!(snap.len(), 1);
        assert!(!snap[0].started_by_lama);
        // The user put it in the list and turned closing on: it is closed too.
        assert_eq!(reg.release(Requester::Game(2), true), vec!["preexisting_reg_app.exe".to_string()]);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!process::is_alive(pid));
    }

    #[test]
    fn app_running_before_stays_open_without_close() {
        let reg = AppRegistry::default();
        let (_d, app) = fake_app("preexisting_keep_app.exe");
        let pid = process::spawn(Path::new(&app.exe_path), &["-n".into(), "60".into(), "127.0.0.1".into()], _d.path(), &[]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(reg.acquire(Requester::Game(5), &app, false).result, StepResult::AlreadyRunning);
        assert!(reg.release(Requester::Game(5), true).is_empty());
        std::thread::sleep(Duration::from_millis(200));
        assert!(process::is_alive(pid));
        process::close_gracefully(pid, Duration::from_millis(100));
    }

    #[test]
    fn manual_start_keeps_app_open_for_games() {
        let reg = AppRegistry::default();
        let (_d, app) = fake_app("manual_reg_app.exe");
        assert_eq!(reg.acquire(Requester::Profile(999), &app, false).result, StepResult::Started);
        assert_eq!(reg.acquire(Requester::Game(3), &app, true).result, StepResult::AlreadyRunning);
        assert!(reg.release(Requester::Game(3), true).is_empty());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(count("manual_reg_app.exe"), 1);
        for p in process::list().into_iter().filter(|p| p.name.eq_ignore_ascii_case("manual_reg_app.exe")) {
            process::close_gracefully(p.pid, Duration::from_millis(100));
        }
    }

    #[test]
    fn child_processes_are_found_by_parent_chain() {
        // cmd.exe copy starts a ping copy: the tree must contain both.
        let reg = AppRegistry::default();
        let d = tempfile::tempdir().unwrap();
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let shell = d.path().join("tree_parent.exe");
        let child = d.path().join("tree_child.exe");
        std::fs::copy(format!("{root}\\System32\\cmd.exe"), &shell).unwrap();
        std::fs::copy(format!("{root}\\System32\\PING.EXE"), &child).unwrap();
        let c = Companion {
            id: None,
            name: "Tree".into(),
            exe_path: shell.to_string_lossy().to_string(),
            args: format!("/d /c \"{}\" -n 60 127.0.0.1", child.display()),
            working_dir: None,
            enabled: true,
            delay_ms: 0,
            keep_open: false,
            detect_name: None,
        };
        assert_eq!(reg.acquire(Requester::Game(4), &c, true).result, StepResult::Started);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(count("tree_child.exe"), 1);
        reg.release(Requester::Game(4), true);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count("tree_child.exe"), 0);
        assert_eq!(count("tree_parent.exe"), 0);
    }
}
