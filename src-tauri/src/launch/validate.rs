//! Validation of user-provided launch configuration. Everything that will be
//! executed passes through here first.

use crate::error::{AppError, AppResult};
use std::path::{Path, PathBuf};

const MAX_ARGS_LEN: usize = 8192;
const MAX_PATH_LEN: usize = 1024;

/// URI schemes LAMA will hand to Windows. Anything else is rejected.
const ALLOWED_URI_PREFIXES: &[&str] = &[
    "steam://",
    "com.epicgames.launcher://",
    "uplay://",
    "amazon-games://",
    "shell:appsfolder\\",
];

/// Split an argument string into separate arguments (Windows conventions:
/// whitespace separates, double quotes group, `\"` is a literal quote).
/// The result is passed to the program directly - no shell is involved.
pub fn split_args(s: &str) -> AppResult<Vec<String>> {
    if s.len() > MAX_ARGS_LEN {
        return Err(AppError::new(tr!("The launch arguments are too long.")));
    }
    if s.chars().any(|c| c == '\0' || (c.is_control() && c != '\t')) {
        return Err(AppError::new(tr!("The launch arguments contain invalid characters.")));
    }
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                chars.next();
                cur.push('"');
                has_token = true;
            }
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if in_quotes {
        return Err(AppError::new(tr!("The launch arguments have an unclosed quote (\").")));
    }
    if has_token {
        args.push(cur);
    }
    Ok(args)
}

/// An absolute path to an existing `.exe` file.
pub fn executable(path: &str) -> AppResult<PathBuf> {
    let p = path.trim();
    if p.is_empty() {
        return Err(AppError::new(tr!("No program file is set.")));
    }
    if p.len() > MAX_PATH_LEN {
        return Err(AppError::new(tr!("The program path is too long.")));
    }
    let pb = PathBuf::from(p);
    if !pb.is_absolute() {
        return Err(AppError::new(tr!("\"{p}\" is not a full path.", p = p)));
    }
    let is_exe = pb.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false);
    if !is_exe {
        return Err(AppError::new(tr!("\"{file_label}\" is not a program (.exe) file.", file_label = file_label(&pb))));
    }
    if !pb.is_file() {
        return Err(AppError::new(tr!("The program file was not found: {p}", p = p)));
    }
    Ok(pb)
}

/// An absolute path to an existing folder.
pub fn directory(path: &str) -> AppResult<PathBuf> {
    let p = path.trim();
    let pb = PathBuf::from(p);
    if p.is_empty() || p.len() > MAX_PATH_LEN || !pb.is_absolute() {
        return Err(AppError::new(tr!("The folder path is not valid.")));
    }
    if !pb.is_dir() {
        return Err(AppError::new(tr!("The folder was not found: {p}", p = p)));
    }
    Ok(pb)
}

pub fn uri(u: &str) -> AppResult<()> {
    let lower = u.to_lowercase();
    let allowed = ALLOWED_URI_PREFIXES.iter().any(|p| lower.starts_with(p));
    if !allowed || u.len() > 2048 || u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
        return Err(AppError::new(tr!("This game's platform launch link is not valid. Rescan your library or switch to launching the executable.")));
    }
    Ok(())
}

/// Working directory to use: the configured one, else the program's folder.
pub fn working_dir(configured: Option<&str>, exe: &Path) -> AppResult<PathBuf> {
    match configured.map(str::trim).filter(|s| !s.is_empty()) {
        Some(d) => directory(d),
        None => Ok(exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("C:\\"))),
    }
}

pub fn file_label(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string())
}

/// Environment variables for a game: simple names, no control characters.
pub fn env_vars(vars: &[crate::models::EnvVar]) -> AppResult<Vec<(String, String)>> {
    if vars.len() > 32 {
        return Err(AppError::new(tr!("A profile can set at most 32 environment variables.")));
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for v in vars {
        let key = v.key.trim();
        if key.is_empty() && v.value.trim().is_empty() {
            continue;
        }
        let valid_key = !key.is_empty()
            && key.len() <= 64
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !key.starts_with(|c: char| c.is_ascii_digit());
        if !valid_key {
            return Err(AppError::new(tr!("\"{key}\" is not a valid variable name. Use letters, digits and _.", key = key)));
        }
        if v.value.len() > 4096 || v.value.chars().any(|c| c.is_control()) {
            return Err(AppError::new(tr!("The value of {key} is too long or contains invalid characters.", key = key)));
        }
        if out.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
            return Err(AppError::new(tr!("{key} is set twice.", key = key)));
        }
        out.push((key.to_string(), v.value.clone()));
    }
    Ok(out)
}

pub fn name(n: &str, what: &str) -> AppResult<String> {
    let n = n.trim();
    // One full sentence per kind, so each can be translated as a whole.
    if n.is_empty() {
        return Err(AppError::new(match what {
            "game" => tr!("Please enter a game name."),
            "app" => tr!("Please enter an app name."),
            "collection" => tr!("Please enter a collection name."),
            _ => tr!("Please enter a profile name."),
        }));
    }
    if n.chars().count() > 120 {
        return Err(AppError::new(match what {
            "game" => tr!("The game name is too long."),
            "app" => tr!("The app name is too long."),
            "collection" => tr!("The collection name is too long."),
            _ => tr!("The profile name is too long."),
        }));
    }
    Ok(n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_arguments() {
        assert_eq!(split_args("").unwrap(), Vec::<String>::new());
        assert_eq!(split_args("-novid  -high").unwrap(), ["-novid", "-high"]);
        assert_eq!(split_args(r#"-config "C:\My Games\cfg.ini" +x"#).unwrap(), ["-config", r"C:\My Games\cfg.ini", "+x"]);
        assert_eq!(split_args(r#"--name=\"Bob\""#).unwrap(), [r#"--name="Bob""#]);
        assert_eq!(split_args(r#""""#).unwrap(), [""]);
        assert!(split_args("\"unclosed").is_err());
        assert!(split_args("a\0b").is_err());
        // Shell metacharacters are just text - never interpreted.
        assert_eq!(split_args("& calc.exe | x").unwrap(), ["&", "calc.exe", "|", "x"]);
    }

    #[test]
    fn validates_executables() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("game.exe");
        let txt = d.path().join("notes.txt");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(&txt, b"x").unwrap();
        assert!(executable(&exe.to_string_lossy()).is_ok());
        assert!(executable(&txt.to_string_lossy()).is_err());
        assert!(executable("game.exe").is_err());
        assert!(executable(&d.path().join("missing.exe").to_string_lossy()).is_err());
        assert!(executable("").is_err());
    }

    #[test]
    fn validates_uris() {
        assert!(uri("steam://rungameid/730").is_ok());
        assert!(uri("shell:AppsFolder\\Microsoft.X_8wekyb3d8bbwe!Game").is_ok());
        assert!(uri("file:///C:/Windows/System32/calc.exe").is_err());
        assert!(uri("steam://run 730").is_err());
        assert!(uri("http://example.com").is_err());
    }

    #[test]
    fn env_vars_are_checked() {
        use crate::models::EnvVar;
        let ok = env_vars(&[EnvVar { key: "DXVK_HUD".into(), value: "fps".into() }]).unwrap();
        assert_eq!(ok, vec![("DXVK_HUD".to_string(), "fps".to_string())]);
        assert!(env_vars(&[EnvVar { key: "1BAD".into(), value: "x".into() }]).is_err());
        assert!(env_vars(&[EnvVar { key: "A B".into(), value: "x".into() }]).is_err());
        assert!(env_vars(&[EnvVar { key: "A".into(), value: "x".into() }, EnvVar { key: "a".into(), value: "y".into() }]).is_err());
        assert!(env_vars(&[EnvVar { key: String::new(), value: String::new() }]).unwrap().is_empty());
    }
}
