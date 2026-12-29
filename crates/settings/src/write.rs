//! Changing a settings file without losing anything in it.

use crate::{
    Error, Result, Value,
    cache::MAX_SOURCE,
    toml::{self, Leaf},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike};

/// Follows symbolic links, including one whose target does not exist yet.
fn resolve(path: &Path) -> Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        match fs::read_link(&path) {
            Ok(to) => path = path.parent().unwrap_or(Path::new("")).join(to),
            Err(_) => return Ok(path),
        }
    }
    Err(Error::Io(io::Error::other("too many symbolic links")))
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        meta => {
            let meta = meta?;
            if !meta.is_file() || meta.len() > MAX_SOURCE {
                return Err(Error::NotEditable);
            }
        }
    }
    Ok(Some(fs::read(path)?))
}

/// Applies `edit` to the file at `path` and replaces it atomically. If another
/// program changes it meanwhile, the edit is made again on the new content.
/// `before_replace` exists so that tests can be that other program.
pub(crate) fn edit_file(
    path: &Path,
    edit: impl Fn(&str) -> Result<String>,
    before_replace: &mut dyn FnMut(),
) -> Result<()> {
    let path = resolve(path)?;
    for _ in 0..4 {
        let old = read(&path)?;
        let text = match &old {
            Some(data) => std::str::from_utf8(data).map_err(|_| Error::NotEditable)?,
            None => "",
        };
        let (bom, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => ("\u{feff}", rest),
            None => ("", text),
        };
        let new = format!("{bom}{}", edit(text)?);
        if old.as_deref() == Some(new.as_bytes()) || (old.is_none() && new.is_empty()) {
            return Ok(());
        }
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(new.as_bytes())?;
        if old.is_some() {
            let permissions = fs::metadata(&path)?.permissions();
            if permissions.readonly() {
                return Err(Error::Io(io::ErrorKind::PermissionDenied.into()));
            }
            file.as_file().set_permissions(permissions)?;
        }
        file.as_file().sync_all()?;
        before_replace();
        // As late as possible; only a change in the instant before the rename is missed.
        if read(&path)? != old {
            continue;
        }
        let replaced = match old {
            Some(_) => file.persist(&path).map(drop),
            None => file.persist_noclobber(&path).map(drop),
        };
        match replaced {
            Ok(()) => {
                #[cfg(unix)]
                // The file is already replaced, so a failure here is not reported.
                let _ = fs::File::open(dir).and_then(|d| d.sync_all());
                return Ok(());
            }
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io(e.error)),
        }
    }
    Err(Error::ChangedOnDisk)
}

/// Whether the value has this name; `"a.b" = 1` and `a.b = 1` are treated alike.
fn named(leaf: &Leaf, name: &str) -> bool {
    leaf.path.join(".") == name
}

/// `text` with the value of `name` set, or removed when `value` is `None`.
/// Comments, order and layout elsewhere stay as they are.
pub(crate) fn set_in(text: &str, name: &str, value: Option<&Value>) -> Result<String> {
    let leaves = toml::leaves(text).map_err(|_| Error::NotEditable)?;
    // The last definition is the one that counts.
    let current = leaves.iter().rfind(|l| named(l, name));
    let out = match (value, current) {
        (Some(value), current) => {
            let new = value.to_toml().ok_or(Error::NotEditable)?;
            match current {
                Some(leaf) => {
                    let mut out = text.to_owned();
                    out.replace_range(leaf.span.clone(), new.to_string().trim());
                    out
                }
                None => insert(text, name, new)?,
            }
        }
        (None, Some(_)) => remove(text, name)?,
        (None, None) => return Ok(text.to_owned()),
    };
    // Make sure the result means what was asked for, and nothing else changed.
    let check = toml::leaves(&out).map_err(|_| Error::NotEditable)?;
    let got = check.iter().rfind(|l| named(l, name)).map(|l| &l.value);
    let others = |list: &[Leaf]| list.iter().filter(|l| !named(l, name)).count();
    if got != value || others(&check) != others(&leaves) {
        return Err(Error::NotEditable);
    }
    Ok(out)
}

/// Keeps Windows line endings, which the TOML writer would change.
fn printed(doc: &DocumentMut, original: &str) -> String {
    let out = doc.to_string();
    if original.contains("\r\n") { out.replace("\r\n", "\n").replace('\n', "\r\n") } else { out }
}

fn insert(text: &str, name: &str, value: toml_edit::Value) -> Result<String> {
    let mut doc: DocumentMut = text.parse().map_err(|_| Error::NotEditable)?;
    let mut parts: Vec<&str> = name.split('.').collect();
    let last = parts.pop().ok_or(Error::NotEditable)?;
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    let mut inline = false;
    for (i, part) in parts.iter().enumerate() {
        if !table.contains_key(part) {
            let new = if inline {
                toml_edit::value(InlineTable::new())
            } else {
                let mut new = Table::new();
                // A header only where values are.
                new.set_implicit(i + 1 < parts.len());
                Item::Table(new)
            };
            table.insert(part, new);
        }
        let item = table.get_mut(part).ok_or(Error::NotEditable)?;
        inline |= item.is_inline_table();
        table = item.as_table_like_mut().ok_or(Error::NotEditable)?;
    }
    table.insert(last, Item::Value(value));
    Ok(printed(&doc, text))
}

/// Removes every definition. A line holding only that definition is cut out, so
/// that comments above it stay.
fn remove(text: &str, name: &str) -> Result<String> {
    let mut out = text.to_owned();
    loop {
        let leaves = toml::leaves(&out).map_err(|_| Error::NotEditable)?;
        let Some(leaf) = leaves.iter().rfind(|l| named(l, name)) else { return Ok(out) };
        let start = out[..leaf.key.start].rfind('\n').map_or(0, |i| i + 1);
        let end = out[leaf.span.end..].find('\n').map_or(out.len(), |i| leaf.span.end + i + 1);
        let before = out[start..leaf.key.start].trim();
        let after = out[leaf.span.end..end].trim();
        let alone = before.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.\"' ".contains(&b))
            && (after.is_empty() || after.starts_with('#'));
        if alone && !leaf.key.is_empty() {
            out.replace_range(start..end, "");
            continue;
        }
        // Inside an inline table: let the TOML writer deal with the commas.
        let mut doc: DocumentMut = out.parse().map_err(|_| Error::NotEditable)?;
        let mut table: &mut dyn TableLike = doc.as_table_mut();
        let (last, parents) = leaf.path.split_last().ok_or(Error::NotEditable)?;
        for part in parents {
            table = table.get_mut(part).and_then(Item::as_table_like_mut).ok_or(Error::NotEditable)?;
        }
        table.remove(last).ok_or(Error::NotEditable)?;
        out = printed(&doc, &out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_nine(t: &str) -> Result<String> {
        set_in(t, "editor.tab_size", Some(&Value::Int(9)))
    }

    #[test]
    fn a_change_by_another_program_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user.toml");
        fs::write(&path, "[editor]\ntab_size = 4\n").unwrap();
        let mut times = 0;
        edit_file(&path, set_nine, &mut || {
            times += 1;
            if times == 1 {
                fs::write(&path, "# theirs\n[editor]\ntab_size = 4\nfont_size = 20\n").unwrap();
            }
        })
        .unwrap();
        assert_eq!(times, 2);
        assert_eq!(fs::read_to_string(&path).unwrap(), "# theirs\n[editor]\ntab_size = 9\nfont_size = 20\n");

        // A program that never stops writing wins, and is not overwritten.
        fs::write(&path, "").unwrap();
        let result = edit_file(&path, set_nine, &mut || {
            times += 1;
            fs::write(&path, format!("x = {times}\n")).unwrap();
        });
        assert!(matches!(result, Err(Error::ChangedOnDisk)));
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("x = {times}\n"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "temporary files left behind");
    }

    #[test]
    fn a_file_created_meanwhile_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.toml");
        let mut first = true;
        edit_file(&path, set_nine, &mut || {
            if std::mem::take(&mut first) {
                fs::write(&path, "# mine\n").unwrap();
            }
        })
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine") && text.contains("tab_size = 9"), "{text}");
    }
}
