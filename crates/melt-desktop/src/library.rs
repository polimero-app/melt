//! The Android file library lives in one app-private folder. Every path the
//! interface sends back is checked against it, and names that come from
//! document providers are untrusted.

use std::path::{Path, PathBuf};

/// `value` as an existing path inside `root`, with `..` and symlinks resolved
/// first so neither can lead out of it. Only absolute paths are accepted: the
/// interface only sends back paths it was given.
pub fn confine(root: &Path, value: &str) -> Option<PathBuf> {
    if value.contains('\0') || !Path::new(value).is_absolute() {
        return None;
    }
    let root = std::fs::canonicalize(root).ok()?;
    let resolved = std::fs::canonicalize(value).ok()?;
    resolved.starts_with(&root).then_some(resolved)
}

/// Whether `uri` names a document from another app's provider. A `file://`
/// URI or one of Melt's own authorities would let the interface read or
/// overwrite Melt's private files through the document bridge.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn document_uri(uri: &str) -> bool {
    const PACKAGE: &str = "app.polimero.melt";
    let Some(rest) = uri.strip_prefix("content://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    // Plain host-like authorities only: `0@…` (another user profile) or
    // percent-escapes would hide Melt's own provider from the comparison.
    !authority.is_empty()
        && authority
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && authority != PACKAGE
        && !authority.starts_with(&format!("{PACKAGE}."))
}

/// A name from a document provider, if it is safe to create as-is: one
/// visible path component of reasonable length.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn file_name(name: &str) -> Option<&str> {
    let plain = !name.trim().is_empty()
        && !name.starts_with('.')
        && name.len() <= 255
        && !name.contains(['/', '\\', '\0']);
    plain.then_some(name)
}

/// Where to put `name` in `directory` without replacing anything there:
/// `cube.3mf`, then `cube (2).3mf`, `cube (3).3mf`, and so on.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn free_name(directory: &Path, name: &str) -> PathBuf {
    let taken = |path: &Path| path.symlink_metadata().is_ok();
    let first = directory.join(name);
    if !taken(&first) {
        return first;
    }
    // `.gcode.3mf` is one extension: it marks a sliced Bambu file.
    let (stem, extension) = match name.strip_suffix(".gcode.3mf") {
        Some(stem) => (stem, ".gcode.3mf"),
        None => match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name, ""),
        },
    };
    (2..)
        .map(|number| directory.join(format!("{stem} ({number}){extension}")))
        .find(|candidate| !taken(candidate))
        .expect("an unused name")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Library");
        std::fs::create_dir_all(root.join("Models")).unwrap();
        std::fs::write(root.join("Models/cube.3mf"), b"x").unwrap();
        (temp, root)
    }

    #[test]
    fn confine_accepts_paths_inside_the_library() {
        let (_temp, root) = library();
        let root = root.canonicalize().unwrap();
        assert_eq!(confine(&root, root.to_str().unwrap()).unwrap(), root);
        let file = root.join("Models/cube.3mf");
        assert_eq!(confine(&root, file.to_str().unwrap()).unwrap(), file);
    }

    #[test]
    fn confine_rejects_escapes() {
        let (temp, root) = library();
        std::fs::write(temp.path().join("secret"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(temp.path().join("secret"), root.join("link")).unwrap();
        let escapes = [
            temp.path().join("secret").to_string_lossy().into_owned(),
            root.join("Models/../../secret")
                .to_string_lossy()
                .into_owned(),
            root.join("link").to_string_lossy().into_owned(),
            "/".to_owned(),
            "Models/cube.3mf".to_owned(),
            String::new(),
            format!("{}\0", root.display()),
            root.join("missing.3mf").to_string_lossy().into_owned(),
        ];
        for escape in escapes {
            assert!(confine(&root, &escape).is_none(), "{escape:?}");
        }
    }

    #[test]
    fn provider_names_must_be_plain_visible_file_names() {
        for good in ["cube.3mf", "Benchy v2 (final).gcode", "peça.stl"] {
            assert_eq!(file_name(good), Some(good), "{good}");
        }
        let long = "a".repeat(256);
        for bad in [
            "",
            ".",
            "..",
            ".hidden.3mf",
            "a/b.3mf",
            "..\\b.3mf",
            "a\0b",
            " ",
            long.as_str(),
        ] {
            assert_eq!(file_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_documents_from_other_providers_cross_the_bridge() {
        for good in [
            "content://com.android.providers.downloads.documents/document/msf%3A12",
            "content://com.android.externalstorage.documents/document/primary%3ADocuments%2Fcube.3mf",
        ] {
            assert!(document_uri(good), "{good}");
        }
        for bad in [
            "file:///data/user/0/app.polimero.melt/melt.yaml",
            "/data/user/0/app.polimero.melt/melt.yaml",
            "content://app.polimero.melt.fileprovider/root/melt.yaml",
            "content://app.polimero.melt/x",
            "CONTENT://app.polimero.melt.fileprovider/x",
            "content://0@app.polimero.melt.fileprovider/x",
            "content://app%2Epolimero.melt.fileprovider/x",
            "content://user:pw@app.polimero.melt/x",
            "content://",
            "",
        ] {
            assert!(!document_uri(bad), "{bad}");
        }
    }

    #[test]
    fn duplicate_names_get_a_number_instead_of_replacing() {
        let (_temp, root) = library();
        let models = root.join("Models");
        assert_eq!(free_name(&models, "new.3mf"), models.join("new.3mf"));
        assert_eq!(free_name(&models, "cube.3mf"), models.join("cube (2).3mf"));
        std::fs::write(models.join("cube (2).3mf"), b"x").unwrap();
        assert_eq!(free_name(&models, "cube.3mf"), models.join("cube (3).3mf"));
        // The number stays outside `.gcode.3mf`, which marks a sliced Bambu file.
        std::fs::write(models.join("plate.gcode.3mf"), b"x").unwrap();
        assert_eq!(
            free_name(&models, "plate.gcode.3mf"),
            models.join("plate (2).gcode.3mf")
        );
        std::fs::write(models.join("v1.2 part.stl"), b"x").unwrap();
        assert_eq!(
            free_name(&models, "v1.2 part.stl"),
            models.join("v1.2 part (2).stl")
        );
        std::fs::write(models.join("README"), b"x").unwrap();
        assert_eq!(free_name(&models, "README"), models.join("README (2)"));
    }
}
