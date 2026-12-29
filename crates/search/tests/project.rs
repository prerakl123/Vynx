#![allow(clippy::single_range_in_vec_init)]
use editor_search::*;
use editor_text::Text;
use std::{
    ops::ControlFlow,
    path::{Path, PathBuf},
};

fn write(root: &Path, path: &str, content: &[u8]) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn options(threads: usize) -> Options {
    Options { threads, ..Options::default() }
}

fn list(root: &Path, options: &Options) -> (Vec<String>, Vec<Problem>, Summary) {
    let (mut files, mut problems) = (Vec::new(), Vec::new());
    let summary = list_files(root, options, &Cancel::default(), |batch| {
        match batch {
            Batch::Found(found) => files.extend(found.iter().map(|p| p.to_string_lossy().replace('\\', "/"))),
            Batch::Problem(p) => problems.push(p),
        }
        ControlFlow::Continue(())
    })
    .unwrap();
    files.sort();
    (files, problems, summary)
}

fn search(
    root: &Path,
    source: &str,
    options: &Options,
    open: &[(PathBuf, Text)],
) -> (Vec<(String, LineMatch)>, Summary) {
    let query = Query { pattern: source.into(), regex: true, ..Query::default() };
    let mut lines = Vec::new();
    let summary =
        search_files(root, &Pattern::new(&query).unwrap(), options, open, &Cancel::default(), |batch| {
            if let Batch::Found(files) = batch {
                for file in files {
                    let path = file.path.to_string_lossy().replace('\\', "/");
                    lines.extend(file.lines.into_iter().map(|l| (path.clone(), l)));
                }
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    lines.sort_by(|a, b| (&a.0, a.1.offset).cmp(&(&b.0, b.1.offset)));
    (lines, summary)
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, ".gitignore", b"target/\n*.log\n");
    write(root, ".ignore", b"vendor\n");
    write(root, ".git/info/exclude", b"private.txt\n");
    write(root, ".git/config", b"needle");
    write(root, ".hidden/a.txt", b"needle");
    write(root, "src/main.rs", b"fn main() {\n    needle();\n}\n");
    write(root, "src/sub/.gitignore", b"skip.rs\n");
    for path in ["src/sub/skip.rs", "target/out.txt", "x.log", "vendor/v.rs", "private.txt", "docs/read.md"] {
        write(root, path, b"needle\n");
    }
    write(root, "image.bin", b"needle\0\0");
    dir
}

#[test]
fn respects_ignore_files_and_filters() {
    let dir = project();
    let root = dir.path();
    for threads in [1, 4] {
        let (files, problems, summary) = list(root, &options(threads));
        assert_eq!(files, ["docs/read.md", "image.bin", "src/main.rs"]);
        assert!(problems.is_empty() && summary.found == 3 && !summary.capped);
        let found =
            |o: &Options| search(root, "needle", o, &[]).0.into_iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(found(&options(threads)), ["docs/read.md", "src/main.rs"]);
        let binary = Options { binary: true, ..options(threads) };
        assert_eq!(found(&binary), ["docs/read.md", "image.bin", "src/main.rs"]);
        let all = Options { hidden: true, ignored: true, ..options(threads) };
        let everything = list(root, &all).0;
        assert!(
            everything.iter().any(|f| f == "target/out.txt")
                && everything.iter().any(|f| f == ".hidden/a.txt")
        );
        assert!(!everything.iter().any(|f| f.starts_with(".git/")));
        let globs = |include: &[&str], exclude: &[&str]| {
            let list = |g: &[&str]| g.iter().map(|s| s.to_string()).collect();
            list_of(root, &Options { include: list(include), exclude: list(exclude), ..options(threads) })
        };
        assert_eq!(globs(&["*.rs"], &[]), ["src/main.rs"]);
        assert_eq!(globs(&["src/"], &[]), ["src/main.rs"]);
        assert_eq!(globs(&[], &["src", "*.bin"]), ["docs/read.md"]);
        assert_eq!(globs(&["docs/*.md", "src/**/*.rs"], &["**/main.*"]), ["docs/read.md"]);
    }
}

fn list_of(root: &Path, options: &Options) -> Vec<String> {
    list(root, options).0
}

#[test]
fn lines_columns_and_previews() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let long = format!("{}needle{}needle\n", "é".repeat(2_000_000), "y".repeat(3_000_000));
    write(root, "long", long.as_bytes());
    write(root, "short", b"\xEF\xBB\xBFone needle two needle\r\n\n\xffneedle\nlast needle");
    let (found, summary) = search(root, "needle", &options(1), &[]);
    assert_eq!(summary.found, 6);
    let short: Vec<_> = found.iter().filter(|f| f.0 == "short").map(|f| &f.1).collect();
    assert_eq!((short[0].line, short[0].column, short[0].offset), (0, 4, 4));
    assert_eq!(short[0].preview, "one needle two needle");
    assert_eq!(short[0].ranges, [4..10, 15..21]);
    assert_eq!((short[1].line, short[1].column, short[1].preview.as_str()), (2, 1, "\u{FFFD}needle"));
    assert_eq!(short[1].ranges, [3..9]);
    assert_eq!((short[2].line, short[2].column, short[2].preview.as_str()), (3, 5, "last needle"));
    let long: Vec<_> = found.iter().filter(|f| f.0 == "long").map(|f| &f.1).collect();
    assert_eq!((long[0].line, long[0].column), (0, 4_000_000));
    assert_eq!((long[1].column, long[1].offset), (7_000_006, 7_000_006));
    for line in long {
        assert!(line.preview.len() <= 250 && line.clipped_start);
        assert_eq!(&line.preview[line.ranges[0].clone()], "needle");
    }
    // Empty matches: one for each line, none after the final break.
    write(root, "ends", b"a\n\nb\n");
    write(root, "empty", b"");
    let only = Options { include: vec!["ends".into(), "empty".into()], ..options(1) };
    let lines: Vec<_> = search(root, "^", &only, &[]).0.iter().map(|f| f.1.line).collect();
    assert_eq!(lines, [0, 1, 2]);
}

#[test]
fn unsaved_documents_replace_the_disk() {
    let dir = project();
    let root = dir.path();
    let open = [
        (root.join("src/main.rs"), Text::from("\n\nunsaved needle")),
        (PathBuf::from("new/file.rs"), Text::from("needle")),
        (PathBuf::from("target/new.rs"), Text::from("needle")),
        (PathBuf::from("x.log"), Text::from("needle")),
    ];
    let (found, _) = search(root, "needle", &options(2), &open);
    let files: Vec<_> = found.iter().map(|f| (f.0.as_str(), f.1.line)).collect();
    // Ignored files on disk stay ignored; ignore rules are not applied to new files.
    assert_eq!(files, [("docs/read.md", 0), ("new/file.rs", 0), ("src/main.rs", 2), ("target/new.rs", 0)]);
}

#[test]
fn limits_and_cancelling() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..500 {
        write(dir.path(), &format!("d{}/f{n}", n % 7), "needle\n".repeat(100).as_bytes());
    }
    for threads in [1, 4] {
        let (found, summary) = search(dir.path(), "needle", &Options { limit: 321, ..options(threads) }, &[]);
        assert_eq!((found.len(), summary.found, summary.capped), (321, 321, true));
        let pattern = Pattern::new(&Query { pattern: "needle".into(), ..Query::default() }).unwrap();
        let cancel = Cancel::default();
        let mut batches = 0;
        let result = search_files(dir.path(), &pattern, &options(threads), &[], &cancel, |_| {
            batches += 1;
            cancel.cancel();
            ControlFlow::Continue(())
        });
        assert!(matches!(result, Err(Error::Cancelled)) && batches == 1);
        let mut batches = 0;
        let summary = search_files(dir.path(), &pattern, &options(threads), &[], &Cancel::default(), |_| {
            batches += 1;
            ControlFlow::Break(())
        });
        assert!(summary.unwrap().found < 50_000 && batches == 1);
    }
    assert!(matches!(
        list_files(&dir.path().join("none"), &options(1), &Cancel::default(), |_| ControlFlow::Continue(())),
        Err(Error::Io(_))
    ));
}

#[cfg(unix)]
#[test]
fn links_loops_and_unreadable_folders() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "a/file", b"needle");
    write(root, "locked/file", b"needle");
    write(root, "unreadable", b"needle");
    symlink("..", root.join("a/up")).unwrap();
    symlink("a/file", root.join("link")).unwrap();
    let close = |path: &str, mode| {
        std::fs::set_permissions(root.join(path), std::fs::Permissions::from_mode(mode)).unwrap()
    };
    close("locked", 0o000);
    close("unreadable", 0o000);
    // The administrator can read everything.
    let guarded = std::fs::read_dir(root.join("locked")).is_err();
    for threads in [1, 4] {
        let (files, problems, _) = list(root, &options(threads));
        assert!(!files.contains(&"link".to_string()));
        assert_eq!(problems.len(), usize::from(guarded));
        let followed = Options { follow_links: true, ..options(threads) };
        let (files, problems, _) = list(root, &followed);
        assert!(files.contains(&"link".to_string()));
        assert!(problems.iter().any(|p| p.kind == ProblemKind::Loop));
        let mut problems = Vec::new();
        let pattern = Pattern::new(&Query { pattern: "needle".into(), ..Query::default() }).unwrap();
        let summary = search_files(root, &pattern, &options(threads), &[], &Cancel::default(), |batch| {
            if let Batch::Problem(p) = batch {
                problems.push(p.path);
            }
            ControlFlow::Continue(())
        })
        .unwrap();
        if guarded {
            problems.sort();
            assert_eq!(problems, [PathBuf::from("locked"), PathBuf::from("unreadable")]);
            assert_eq!(summary.found, 1);
        }
    }
    close("locked", 0o755);
}

#[test]
fn a_skipped_file_is_not_searched_and_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "needle\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "needle\n").unwrap();
    let pattern =
        editor_search::Pattern::new(&editor_search::Query { pattern: "needle".into(), ..Default::default() });
    for threads in [1, 4] {
        let skip = editor_search::Skip(std::sync::Arc::new(|path: &std::path::Path| path.ends_with("a.txt")));
        let options = Options { skip: Some(skip), limit: 1, ..options(threads) };
        let mut found = Vec::new();
        let summary = editor_search::search_files(
            dir.path(),
            pattern.as_ref().unwrap(),
            &options,
            &[],
            &editor_search::Cancel::default(),
            |batch| {
                if let editor_search::Batch::Found(files) = batch {
                    found.extend(files.into_iter().map(|f| f.path));
                }
                std::ops::ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(found, [std::path::PathBuf::from("b.txt")]);
        assert_eq!((summary.found, summary.capped), (1, false));
    }
}
