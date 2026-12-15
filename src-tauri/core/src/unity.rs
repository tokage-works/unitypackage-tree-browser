//! 展開先が Unity のプロジェクトの中かを調べる。
//! .meta を出さずに `Assets` の下へ入れると、Unity が GUID を振り直し、Prefab とマテリアルなどのつながりが切れるため。

use std::path::{Component, Path, PathBuf};

/// `dest` が Unity のプロジェクトの中なら、そのプロジェクトのフォルダ。
/// プロジェクトのフォルダは `Assets` と `ProjectSettings` の両方を持つ。中とは、そのフォルダそのもの（`Assets/…` の形で
/// 書き出すと `Assets` に入る）か、`Assets` の下。`dest` はまだ無いフォルダでもよい
pub fn project_of(dest: &Path) -> Option<PathBuf> {
    for root in dest.ancestors() {
        if root.as_os_str().is_empty() {
            break;
        }
        if !(root.join("Assets").is_dir() && root.join("ProjectSettings").is_dir()) {
            continue;
        }
        let rest = strip_prefix_ignore_case(dest, root)?;
        let mut parts = rest
            .components()
            .filter(|c| !matches!(c, Component::CurDir));
        return match parts.next() {
            None => Some(root.to_path_buf()),
            Some(Component::Normal(first)) if first.eq_ignore_ascii_case("Assets") => {
                Some(root.to_path_buf())
            }
            // プロジェクトの中でも、Assets の外（Library・Packages など）は対象にしない
            _ => None,
        };
    }
    None
}

/// 大文字と小文字を区別せずに、`path` から `prefix` を外す（Windows のパスは区別しないため）
fn strip_prefix_ignore_case<'a>(path: &'a Path, prefix: &Path) -> Option<&'a Path> {
    let mut rest = path.components();
    for want in prefix.components() {
        let got = rest.next()?;
        if !got
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&want.as_os_str().to_string_lossy())
        {
            return None;
        }
    }
    Some(rest.as_path())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "uptb-unity-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Assets").join("Models")).unwrap();
        fs::create_dir_all(root.join("ProjectSettings")).unwrap();
        fs::create_dir_all(root.join("Library")).unwrap();
        root
    }

    #[test]
    fn assets_の下とプロジェクトの直下は中とみなす() {
        let root = project("inside");
        assert_eq!(project_of(&root), Some(root.clone()));
        assert_eq!(project_of(&root.join("Assets")), Some(root.clone()));
        assert_eq!(
            project_of(&root.join("Assets").join("Models")),
            Some(root.clone())
        );
        // まだ無いフォルダ
        assert_eq!(
            project_of(&root.join("Assets").join("New").join("Deep")),
            Some(root.clone())
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn 大文字と小文字は区別しない() {
        let root = project("case");
        let upper = PathBuf::from(root.to_string_lossy().to_uppercase());
        assert!(project_of(&upper.join("ASSETS").join("models")).is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn assets_の外とプロジェクトでないフォルダは対象にしない() {
        let root = project("outside");
        assert_eq!(project_of(&root.join("Library")), None);
        assert_eq!(
            project_of(&root.parent().unwrap().join("somewhere-else")),
            None
        );
        fs::remove_dir_all(root.join("ProjectSettings")).unwrap();
        assert_eq!(project_of(&root.join("Assets")), None);
        let _ = fs::remove_dir_all(&root);
    }
}
