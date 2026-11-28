//! Crates embed copies of repository files (crates/*/assets/<repo path>) so
//! they can be packaged for crates.io. The repository file is the source of
//! truth; a stale copy fails here. Fix with `python scripts/sync-crate-assets.py`.

use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn crate_asset_copies_equal_the_repository_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut checked = 0;
    for krate in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let assets = krate.path().join("assets");
        if !assets.is_dir() {
            continue;
        }
        let mut copies = Vec::new();
        files(&assets, &mut copies);
        for copy in copies {
            let rel = copy.strip_prefix(&assets).unwrap();
            let origin = root.join(rel);
            let a = std::fs::read(&copy).unwrap();
            let b = std::fs::read(&origin)
                .unwrap_or_else(|_| panic!("{} has no repository original", copy.display()));
            assert!(
                a == b,
                "{} differs from {}; run python scripts/sync-crate-assets.py",
                copy.display(),
                origin.display()
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 34,
        "expected the embedded assets, found {checked}"
    );
}
