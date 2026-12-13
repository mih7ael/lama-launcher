//! Thin, safe wrappers around the Win32 process APIs used by the launcher.
//!
//! - Process lists come from a ToolHelp snapshot (cheap, ~1 ms) and are only
//!   taken at launch time and while waiting for a game to appear.
//! - Waiting for a process to exit uses a kernel wait on the process handle
//!   (`WaitForSingleObject`), so a running game costs no CPU to monitor.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessId, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    INFINITE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SW_SHOWNORMAL, WM_CLOSE};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const STILL_ACTIVE: u32 = 259;
const ERROR_ELEVATION_REQUIRED: i32 = 740;

#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    /// Pid of the process that started this one (may since have exited or,
    /// rarely, been reused - compare creation times before trusting it).
    pub parent: u32,
}

/// Owned process handle, closed on drop.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open(pid: u32, access: u32) -> Option<Handle> {
    if pid == 0 {
        return None;
    }
    let h = unsafe { OpenProcess(access, 0, pid) };
    if h.is_null() {
        None
    } else {
        Some(Handle(h))
    }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Change a process's priority class. Only Normal, Above normal and High
/// are offered (never Realtime).
pub fn set_priority(pid: u32, p: crate::models::GamePriority) -> bool {
    use windows_sys::Win32::System::Threading::{SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION};
    let class = match p {
        crate::models::GamePriority::Normal => NORMAL_PRIORITY_CLASS,
        crate::models::GamePriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        crate::models::GamePriority::High => HIGH_PRIORITY_CLASS,
    };
    let Some(h) = open(pid, PROCESS_SET_INFORMATION) else { return false };
    // SAFETY: valid handle with PROCESS_SET_INFORMATION.
    unsafe { SetPriorityClass(h.0, class) != 0 }
}

/// Priority class of a process (tests and diagnostics).
#[cfg(test)]
pub fn priority_class(pid: u32) -> u32 {
    use windows_sys::Win32::System::Threading::GetPriorityClass;
    let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return 0 };
    unsafe { GetPriorityClass(h.0) }
}

/// Snapshot of all running processes (pid + executable file name).
pub fn list() -> Vec<ProcInfo> {
    let mut out = Vec::with_capacity(256);
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return out;
        }
        let _guard = Handle(snap);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.push(ProcInfo {
                    pid: entry.th32ProcessID,
                    name: String::from_utf16_lossy(&entry.szExeFile[..len]),
                    parent: entry.th32ParentProcessID,
                });
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
    }
    out
}

/// Full executable path of a process. Works for most processes including
/// elevated ones; returns `None` for protected system processes.
pub fn image_path(pid: u32) -> Option<PathBuf> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    if ok == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// When the process was created (FILETIME ticks). Together with the pid this
/// identifies a process reliably: pids are reused, creation times are not.
pub fn creation_time(pid: u32) -> Option<u64> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    let ok = unsafe { GetProcessTimes(h.0, &mut created, &mut exited, &mut kernel, &mut user) };
    (ok != 0).then(|| ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
}

pub fn is_alive(pid: u32) -> bool {
    let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut code: u32 = 0;
    unsafe { GetExitCodeProcess(h.0, &mut code) != 0 && code == STILL_ACTIVE }
}

/// Handle that can be waited on. Opening it early protects against pid reuse.
pub struct Waitable(Handle);

pub fn waitable(pid: u32) -> Option<Waitable> {
    open(pid, PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION).map(Waitable)
}

impl Waitable {
    /// Block until the process exits. Uses no CPU while waiting.
    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.0 .0, INFINITE);
        }
    }

    /// Returns true if the process exited within `timeout`.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        unsafe { WaitForSingleObject(self.0 .0, timeout.as_millis().min(u32::MAX as u128 - 1) as u32) == WAIT_OBJECT_0 }
    }
}

/// Wait for a process to exit. Falls back to slow polling when the process
/// cannot be opened for waiting (very rare, e.g. protected processes).
pub fn wait_for_exit(pid: u32) {
    match waitable(pid) {
        Some(w) => w.wait(),
        None => {
            while is_alive(pid) || list().iter().any(|p| p.pid == pid) {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

struct WindowSearch {
    pid: u32,
    windows: Vec<HWND>,
}

unsafe extern "system" fn collect_windows(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
    let search = &mut *(lparam as *mut WindowSearch);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == search.pid {
        search.windows.push(hwnd);
    }
    1
}

struct ManySearch<'a> {
    pids: &'a [u32],
    windows: Vec<(u32, HWND)>,
}

unsafe extern "system" fn collect_many(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
    let search = &mut *(lparam as *mut ManySearch);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if search.pids.contains(&pid) {
        search.windows.push((pid, hwnd));
    }
    1
}

fn windows_of(pids: &[u32]) -> Vec<(u32, HWND)> {
    let mut search = ManySearch { pids, windows: Vec::new() };
    unsafe { EnumWindows(Some(collect_many), &mut search as *mut ManySearch as LPARAM) };
    search.windows
}

/// Close several processes at once: WM_CLOSE to all of their windows, then
/// wait for all of them together. Processes still running are terminated
/// after `timeout`, or sooner once none of them shows a window any more
/// (tray apps like Discord hide instead of quitting, so waiting longer only
/// delays them). Every process gets at least `min_grace` to save and exit.
pub fn close_all(pids: &[u32], min_grace: Duration, timeout: Duration) {
    let waiters: Vec<(u32, Waitable)> = pids.iter().filter_map(|&p| waitable(p).map(|w| (p, w))).collect();
    if waiters.is_empty() {
        return;
    }
    let alive: Vec<u32> = waiters.iter().map(|(p, _)| *p).collect();
    for (_, hwnd) in windows_of(&alive) {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
    let start = Instant::now();
    let mut left: Vec<&(u32, Waitable)> = waiters.iter().collect();
    loop {
        left.retain(|(_, w)| !w.wait_timeout(Duration::ZERO));
        let elapsed = start.elapsed();
        if left.is_empty() || elapsed >= timeout {
            break;
        }
        if elapsed >= min_grace {
            let pids: Vec<u32> = left.iter().map(|(p, _)| *p).collect();
            let showing = windows_of(&pids).iter().any(|(_, h)| unsafe { IsWindowVisible(*h) } != 0);
            if !showing {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    for (pid, _) in left {
        if let Some(h) = open(*pid, PROCESS_TERMINATE) {
            unsafe { TerminateProcess(h.0, 0) };
        }
    }
}

/// Ask a process to close by sending WM_CLOSE to its top-level windows; if it
/// is still running after `timeout`, terminate it. Only called for apps LAMA
/// started for a profile that closes its apps, and for a game the user chose
/// to stop (after confirming).
pub fn close_gracefully(pid: u32, timeout: Duration) -> bool {
    let Some(waiter) = waitable(pid) else { return !is_alive(pid) };
    let mut search = WindowSearch { pid, windows: Vec::new() };
    unsafe {
        EnumWindows(Some(collect_windows), &mut search as *mut WindowSearch as LPARAM);
        for hwnd in &search.windows {
            PostMessageW(*hwnd, WM_CLOSE, 0, 0);
        }
    }
    if !search.windows.is_empty() && waiter.wait_timeout(timeout) {
        return true;
    }
    match open(pid, PROCESS_TERMINATE) {
        Some(h) => unsafe { TerminateProcess(h.0, 0) != 0 },
        None => false,
    }
}

/// Quote one argument following the rules of `CommandLineToArgvW`.
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// ShellExecuteEx wrapper. Used for URI protocols (steam://, ...) and for
/// executables that require elevation (Windows shows the UAC prompt).
/// Returns the pid when Windows hands back a process handle.
pub fn shell_execute(file: &str, params: Option<&str>, dir: Option<&Path>) -> Result<Option<u32>, String> {
    let verb = wide(std::ffi::OsStr::new("open"));
    let file_w = wide(std::ffi::OsStr::new(file));
    let params_w = params.map(|p| wide(std::ffi::OsStr::new(p)));
    let dir_w = dir.map(|d| wide(d.as_os_str()));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file_w.as_ptr();
        info.lpParameters = params_w.as_ref().map(|p| p.as_ptr()).unwrap_or(std::ptr::null());
        info.lpDirectory = dir_w.as_ref().map(|d| d.as_ptr()).unwrap_or(std::ptr::null());
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            let err = std::io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(1223) => tr!("The request was cancelled."),
                Some(1155) => tr!("No application is registered to open this link. Is the platform client installed?"),
                Some(2) | Some(3) => tr!("The file could not be found."),
                _ => err.to_string(),
            });
        }
        let process: HANDLE = info.hProcess as *mut c_void;
        if process.is_null() {
            return Ok(None);
        }
        let pid = GetProcessId(process);
        CloseHandle(process);
        Ok((pid != 0).then_some(pid))
    }
}

/// Start an executable as an independent process (no shell involved, so
/// arguments are never interpreted as commands). The child keeps running when
/// LAMA exits. Falls back to ShellExecute when the program needs elevation.
/// `env` adds or overrides environment variables for the new process only.
pub fn spawn(exe: &Path, args: &[String], cwd: &Path, env: &[(String, String)]) -> Result<u32, String> {
    let result = Command::new(exe)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir(cwd)
        .creation_flags(CREATE_NEW_PROCESS_GROUP)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match result {
        Ok(child) => Ok(child.id()),
        // Elevated programs are started by Windows itself, which cannot pass
        // extra environment variables; they inherit LAMA's environment.
        Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            let params: Vec<String> = args.iter().map(|a| quote_arg(a)).collect();
            let params = params.join(" ");
            shell_execute(&exe.to_string_lossy(), (!params.is_empty()).then_some(params.as_str()), Some(cwd))?
                .ok_or_else(|| tr!("The program was started but could not be tracked."))
        }
        Err(e) => Err(match e.raw_os_error() {
            Some(2) | Some(3) => tr!("The file could not be found."),
            Some(5) => tr!("Windows denied access to this file."),
            Some(193) => tr!("This file is not a valid Windows program."),
            _ => e.to_string(),
        }),
    }
}

/// Case-insensitive path comparison.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let a = a.to_string_lossy().replace('/', "\\");
    let b = b.to_string_lossy().replace('/', "\\");
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// True if `path` is inside directory `dir`.
pub fn is_inside(path: &Path, dir: &Path) -> bool {
    let p = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut d = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    if !d.ends_with('\\') {
        d.push('\\');
    }
    p.starts_with(&d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_own_process_with_path() {
        let me = std::process::id();
        let procs = list();
        assert!(procs.iter().any(|p| p.pid == me));
        let exe = std::env::current_exe().unwrap();
        assert!(same_path(&image_path(me).unwrap(), &exe));
        assert!(is_alive(me));
        assert!(creation_time(me).is_some());
        assert_eq!(creation_time(me), creation_time(me));
    }

    #[test]
    fn quoting_matches_windows_rules() {
        assert_eq!(quote_arg("simple"), "simple");
        assert_eq!(quote_arg("with space"), "\"with space\"");
        assert_eq!(quote_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_arg("C:\\dir\\"), "C:\\dir\\");
        assert_eq!(quote_arg("C:\\my dir\\"), "\"C:\\my dir\\\\\"");
        assert_eq!(quote_arg(""), "\"\"");
    }

    #[test]
    fn path_helpers() {
        assert!(same_path(Path::new("C:/Games/X/"), Path::new("c:\\games\\x")));
        assert!(is_inside(Path::new("C:\\Games\\X\\bin\\x.exe"), Path::new("c:\\games\\x")));
        assert!(!is_inside(Path::new("C:\\Games\\X2\\x.exe"), Path::new("C:\\Games\\X")));
    }
}

#[cfg(test)]
mod close_all_tests {
    use super::*;

    fn form(tray: bool) -> std::process::Child {
        let on_close = if tray { "$f.add_FormClosing({ $_.Cancel = $true; $f.Hide() });" } else { "" };
        let script = format!("Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.Form; $f.Text = 'lama-close-test'; {on_close} [System.Windows.Forms.Application]::Run($f)");
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).spawn().unwrap()
    }

    #[test]
    #[ignore = "opens test windows"]
    fn closes_tray_and_normal_apps_together() {
        let mut kids: Vec<_> = (0..3).map(|_| form(true)).chain([form(false)]).collect();
        let pids: Vec<u32> = kids.iter().map(|k| k.id()).collect();
        let t = Instant::now();
        while windows_of(&pids).iter().filter(|(_, h)| unsafe { IsWindowVisible(*h) } != 0).count() < 4 {
            assert!(t.elapsed() < Duration::from_secs(30), "test windows did not open");
            std::thread::sleep(Duration::from_millis(200));
        }
        let t = Instant::now();
        close_all(&pids, Duration::from_millis(1500), Duration::from_secs(6));
        let took = t.elapsed();
        for k in &mut kids {
            let status = k.wait().unwrap();
            println!("exit {status:?}");
        }
        println!("closed 4 apps in {took:?}");
        assert!(took < Duration::from_millis(2500), "took {took:?}");
    }
}
