//! What the app remembers between runs: the projects folder and the recently
//! opened projects. Stored as plain lines in `%APPDATA%\PlanPaint\desktop.txt`
//! (`root=<dir>`, `recent=<dir>`), so a broken file only loses the list.

use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 12;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Settings {
    /// Where new projects are created and listed.
    pub root: Option<PathBuf>,
    /// Most recent first.
    pub recent: Vec<PathBuf>,
    /// Texture library (ambientCG files) for style materials.
    pub textures: Option<PathBuf>,
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("PlanPaint").join("desktop.txt"))
}

impl Settings {
    pub fn load() -> Self {
        file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(f) = file() else { return };
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, self.render());
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("root", v)) if !v.is_empty() => s.root = Some(PathBuf::from(v)),
                Some(("textures", v)) if !v.is_empty() => s.textures = Some(PathBuf::from(v)),
                Some(("recent", v)) if !v.is_empty() && s.recent.len() < MAX_RECENT => {
                    s.recent.push(PathBuf::from(v))
                }
                _ => {}
            }
        }
        s
    }

    fn render(&self) -> String {
        let mut out = String::new();
        if let Some(r) = &self.root {
            out += &format!("root={}\n", r.display());
        }
        if let Some(t) = &self.textures {
            out += &format!("textures={}\n", t.display());
        }
        for r in &self.recent {
            out += &format!("recent={}\n", r.display());
        }
        out
    }

    /// Moves `dir` to the front of the recent list.
    pub fn touch(&mut self, dir: &Path) {
        self.recent.retain(|d| d != dir);
        self.recent.insert(0, dir.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    /// The projects folder, or `Documents\PlanPaint` when none was chosen.
    pub fn root_or_default(&self) -> PathBuf {
        self.root.clone().unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join("Documents")
                .join("PlanPaint")
        })
    }
}

/// Project directories directly under `root` (those with a `project.json`),
/// by name.
pub fn projects_in(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("project.json").is_file())
        .collect();
    out.sort();
    out
}

/// A folder name for a new project made from `pdf`: the file name without
/// its extension, with characters Windows forbids replaced, made unique
/// under `root` with " 2", " 3", ...
pub fn new_project_dir(root: &Path, pdf: &Path) -> PathBuf {
    let stem = pdf
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut name: String = stem
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    name = name.trim().trim_end_matches('.').to_string();
    if name.is_empty() {
        name = "proje".into();
    }
    let mut dir = root.join(&name);
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{name} {n}"));
        n += 1;
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_recent_order() {
        let mut s = Settings {
            root: Some(PathBuf::from(r"D:\projeler")),
            recent: vec![],
            textures: Some(PathBuf::from(r"D:\dokular")),
        };
        s.touch(Path::new(r"D:\a"));
        s.touch(Path::new(r"D:\b"));
        s.touch(Path::new(r"D:\a"));
        assert_eq!(s.recent, [PathBuf::from(r"D:\a"), PathBuf::from(r"D:\b")]);
        assert_eq!(Settings::parse(&s.render()), s);
        assert_eq!(
            Settings::parse("junk\nroot=\nrecent=x"),
            Settings {
                root: None,
                recent: vec![PathBuf::from("x")],
                textures: None,
            }
        );
    }

    #[test]
    fn new_project_names_are_safe_and_unique() {
        let root = std::env::temp_dir().join(format!("pp-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let d = new_project_dir(&root, Path::new(r"C:\x\Kat: 1?.pdf"));
        assert_eq!(d.file_name().unwrap(), "Kat_ 1_");
        std::fs::create_dir_all(&d).unwrap();
        let d2 = new_project_dir(&root, Path::new(r"C:\y\Kat: 1?.pdf"));
        assert_eq!(d2.file_name().unwrap(), "Kat_ 1_ 2");
        assert_eq!(
            new_project_dir(&root, Path::new("...pdf"))
                .file_name()
                .unwrap(),
            "proje"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
