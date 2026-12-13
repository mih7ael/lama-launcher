//! Minimal parser for Valve's text KeyValues format (libraryfolders.vdf,
//! appmanifest_*.acf).

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Str(String),
    Obj(Vec<(String, Vdf)>),
}

impl Vdf {
    /// Case-insensitive child lookup.
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Obj(items) => items.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Vdf::Str(_) => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Vdf::Str(s)) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Obj(items) => items,
            Vdf::Str(_) => &[],
        }
    }
}

struct Parser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        loop {
            match self.chars.peek() {
                Some(c) if c.is_whitespace() => {
                    self.chars.next();
                }
                Some('/') => {
                    // `//` comment until end of line
                    let mut clone = self.chars.clone();
                    clone.next();
                    if clone.peek() == Some(&'/') {
                        for c in self.chars.by_ref() {
                            if c == '\n' {
                                break;
                            }
                        }
                    } else {
                        return;
                    }
                }
                Some('[') => {
                    // Platform conditional like [$WIN32] - ignored.
                    for c in self.chars.by_ref() {
                        if c == ']' {
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn token(&mut self) -> Option<String> {
        self.skip_ws();
        match self.chars.peek()? {
            '"' => {
                self.chars.next();
                let mut s = String::new();
                while let Some(c) = self.chars.next() {
                    match c {
                        '"' => return Some(s),
                        '\\' => match self.chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        _ => s.push(c),
                    }
                }
                Some(s)
            }
            '{' | '}' => None,
            _ => {
                let mut s = String::new();
                while let Some(&c) = self.chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    self.chars.next();
                }
                Some(s)
            }
        }
    }

    fn object(&mut self, depth: usize) -> Vec<(String, Vdf)> {
        let mut items = Vec::new();
        if depth > 64 {
            return items;
        }
        loop {
            self.skip_ws();
            match self.chars.peek() {
                None => return items,
                Some('}') => {
                    self.chars.next();
                    return items;
                }
                _ => {}
            }
            let Some(key) = self.token() else {
                // Stray '{' without key: skip it.
                self.chars.next();
                continue;
            };
            self.skip_ws();
            if self.chars.peek() == Some(&'{') {
                self.chars.next();
                let child = self.object(depth + 1);
                items.push((key, Vdf::Obj(child)));
            } else if let Some(value) = self.token() {
                items.push((key, Vdf::Str(value)));
            }
        }
    }
}

pub fn parse(text: &str) -> Vdf {
    let text = text.trim_start_matches('\u{feff}');
    let mut p = Parser { chars: text.chars().peekable() };
    Vdf::Obj(p.object(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders() {
        let text = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"apps"
		{
			"228980"		"0"
			"730"		"36000000000"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"   // comment
	}
}"#;
        let v = parse(text);
        let lf = v.get("LibraryFolders").unwrap();
        let paths: Vec<&str> = lf.entries().iter().filter_map(|(_, e)| e.str("path")).collect();
        assert_eq!(paths, ["C:\\Program Files (x86)\\Steam", "D:\\SteamLibrary"]);
        assert_eq!(lf.get("0").unwrap().get("apps").unwrap().str("730"), Some("36000000000"));
    }

    #[test]
    fn parses_app_manifest_with_escapes() {
        let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike \\\"2\\\"\"\n\t\"installdir\"\t\"Counter-Strike Global Offensive\"\n}";
        let v = parse(text);
        let app = v.get("appstate").unwrap();
        assert_eq!(app.str("appid"), Some("730"));
        assert_eq!(app.str("name"), Some("Counter-Strike \"2\""));
    }

    #[test]
    fn truncated_input_does_not_panic() {
        let v = parse("\"a\" { \"b\" { \"c\" \"d");
        assert!(v.get("a").is_some());
    }
}
