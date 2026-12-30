use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
pub type Files = BTreeMap<String, String>;
pub struct Draft {
    pub path: String,
    pub before: String,
    pub after: String,
}
pub fn root() -> Option<PathBuf> {
    let mut dirs = vec![];
    if let Ok(path) = std::env::current_exe() {
        dirs.push(path.parent()?.to_owned())
    }
    if let Ok(path) = std::env::current_dir() {
        dirs.push(path)
    }
    if let Some(path) = std::env::var_os("RELAY_WORKSPACE") {
        dirs = vec![PathBuf::from(path)]
    }
    dirs.into_iter()
        .filter_map(|p| p.canonicalize().ok())
        .find(|dir| {
            dir.join("src/agent.rs").is_file()
                && fs::read_to_string(dir.join("Cargo.toml"))
                    .is_ok_and(|s| s.contains("name = \"relay-core\""))
        })
}
fn regular(p: &Path) -> bool {
    let Ok(md) = p.symlink_metadata() else {
        return false;
    };
    if md.is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if md.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
}
fn gather(root: &Path, rel: &Path, out: &mut Files, remaining: &mut usize) {
    if rel.components().count() > 6 || *remaining == 0 {
        return;
    }
    let path = root.join(rel);
    if !regular(&path) {
        return;
    }
    if path.is_dir() {
        if let Ok(it) = fs::read_dir(path) {
            for item in it.flatten().take(256) {
                let name = item.file_name();
                let Some(name) = name.to_str() else { continue };
                if name.starts_with('.')
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                {
                    continue;
                }
                gather(root, &rel.join(name), out, remaining)
            }
        }
        return;
    }
    let allowed = matches!(
        rel.extension().and_then(|s| s.to_str()),
        Some("rs" | "toml" | "md" | "js" | "html" | "css" | "py" | "sql" | "lua")
    );
    if !allowed
        || !path.is_file()
        || path
            .metadata()
            .map_or(true, |m| m.len() > 65536 || m.len() as usize > *remaining)
    {
        return;
    }
    if let Ok(s) = fs::read_to_string(path) {
        *remaining -= s.len();
        out.insert(rel.to_string_lossy().replace('\\', "/"), s);
    }
}
pub fn snapshot(dir: Option<&Path>) -> Files {
    let mut files = Files::new();
    let mut cap = 2_097_152;
    if let Some(dir) = dir {
        for path in [
            "README.md",
            "Cargo.toml",
            "src",
            "ui",
            "tests",
            "docs",
            "migrations",
            "redis",
        ] {
            gather(dir, Path::new(path), &mut files, &mut cap)
        }
    }
    files
}
fn write_new(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(p)?;
    f.write_all(bytes)?;
    f.sync_all()
}
pub fn apply(dir: &Path, draft: &Draft) -> Api<String> {
    let conflict = || {
        fault(
            409,
            "Файл изменился или больше недоступен. Сгенерируй правку заново.",
        )
    };
    if snapshot(Some(dir)).get(&draft.path) != Some(&draft.before) {
        return Err(conflict());
    }
    let file = dir.join(&draft.path);
    let parent = file.parent().ok_or_else(conflict)?;
    let canonical = file.canonicalize().map_err(|_| conflict())?;
    if !canonical.starts_with(dir) || !regular(&file) {
        return Err(conflict());
    }
    let id = random();
    let backup = parent.join(format!(".relay-{id}.bak"));
    let temp = parent.join(format!(".relay-{id}.tmp"));
    let save = || {
        fault(
            500,
            "Не удалось записать файл. Проверь разрешения на папку проекта.",
        )
    };
    write_new(&backup, draft.before.as_bytes()).map_err(|_| save())?;
    write_new(&temp, draft.after.as_bytes()).map_err(|_| save())?;
    if fs::read_to_string(&file).ok().as_ref() != Some(&draft.before) {
        return Err(conflict());
    }
    fs::rename(&temp, &file).map_err(|_| save())?;
    Ok(backup
        .strip_prefix(dir)
        .map_err(|_| save())?
        .to_string_lossy()
        .to_string())
}
pub fn report(files: &Files) -> Value {
    let count = files.values().map(|s| s.lines().count()).sum::<usize>();
    let rust = files.keys().filter(|s| s.ends_with(".rs")).count();
    let tests = files
        .iter()
        .filter(|(k, _)| k.ends_with(".rs"))
        .map(|(_, s)| s.matches("#[test]").count() + s.matches("#[tokio::test").count())
        .sum::<usize>();
    json!({"files":files.len(),"rust":rust,"lines":count,"tests":tests,"paths":files.keys().collect::<Vec<_>>()})
}
