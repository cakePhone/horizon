//! A crate's source tree as the tools walk it: each file with its module path and the `cfg`s it
//! is compiled under, following `mod` declarations, `#[path]`s and inline modules.

use quote::ToTokens;
use std::{
    borrow::Borrow,
    fs,
    path::{Path, PathBuf},
};
use syn::Item;

/// A source file of a crate, with its module path and the `cfg`s it is compiled under.
#[derive(Clone)]
pub struct ModuleFile {
    pub module: String,
    pub path: PathBuf,
    /// The conditions of the `mod` declarations and `include!` calls that lead to it, outermost first.
    pub cfg: Vec<String>,
}

/// The `cfg` conditions in `attrs`, as written, except `cfg(test)`.
pub fn conditions(attrs: &[syn::Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg") && !test_only(std::slice::from_ref(attr)))
        .filter_map(|attr| attr.parse_args::<syn::Meta>().ok())
        .map(|meta| meta.to_token_stream().to_string())
        .collect()
}

/// Whether an item is compiled only into tests, explicitly or by `#[test]`/`#[bench]`.
pub fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || attr.path().is_ident("bench")
            || (attr.path().is_ident("cfg")
                && matches!(attr.parse_args::<syn::Meta>(), Ok(syn::Meta::Path(path)) if path.is_ident("test")))
    })
}

/// A module file still to read: its module path, file, children's folder and conditions.
type Pending = (String, PathBuf, PathBuf, Vec<String>);

/// The files of the module `module`, read from `path` (its children in `dir`), following `mod`
/// declarations (and `#[path]`s, and inline modules that declare files), each read with `parse`
/// (which may answer with a shared file it has parsed before).
/// With `every_build`, a module behind a `cfg` is left out with everything under it; without, it
/// is kept with its conditions. Unless `include_tests`, test-only modules are left out, including
/// files gated by inner attributes.
pub fn walk_module_files<F: Borrow<syn::File>>(
    module: String,
    path: PathBuf,
    dir: PathBuf,
    every_build: bool,
    include_tests: bool,
    mut parse: impl FnMut(&Path, &str) -> Result<F, String>,
) -> Result<Vec<ModuleFile>, String> {
    let mut files = Vec::new();
    let mut pending = vec![((module, path, dir, Vec::new()), Vec::new())];
    let mut discovered = Vec::new();
    while let Some(((module, path, dir, cfg), mut ancestors)) = pending.pop() {
        // A missing file may be the unused default of a module whose targets all name their
        // files with `cfg_attr`.
        if !path.is_file() {
            continue;
        }
        let canonical = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if ancestors.contains(&canonical) {
            continue;
        }
        ancestors.push(canonical);
        let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = parse(&path, &source)?;
        let file: &syn::File = parsed.borrow();
        if (!include_tests && test_only(&file.attrs)) || (every_build && gated(&file.attrs)) {
            continue;
        }
        let cfg = cfg
            .into_iter()
            .chain(conditions(&file.attrs))
            .collect::<Vec<_>>();
        let here = path
            .parent()
            .expect("a source file has a folder")
            .to_owned();
        children(
            &module,
            &file.items,
            &here,
            &dir,
            &here,
            &cfg,
            every_build,
            include_tests,
            &mut discovered,
        );
        pending.extend(discovered.drain(..).map(|child| (child, ancestors.clone())));
        files.push(ModuleFile { module, path, cfg });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Queues the module files `items` declare, looking inside inline modules too: a file module
/// declared in `mod a { mod b; }` lives in `dir/a/b.rs`. A `#[path]` is relative to `here`.
fn children(
    module: &str,
    items: &[Item],
    here: &Path,
    dir: &Path,
    include_directory: &Path,
    cfg: &[String],
    every_build: bool,
    include_tests: bool,
    pending: &mut Vec<Pending>,
) {
    for item in items {
        if let Item::Macro(included) = item
            && included.mac.path.is_ident("include")
            && (include_tests || !test_only(&included.attrs))
            && !(every_build && gated(&included.attrs))
            && let Ok(relative) = syn::parse2::<syn::LitStr>(included.mac.tokens.clone())
        {
            pending.push((
                module.to_owned(),
                include_directory.join(relative.value()),
                dir.to_owned(),
                cfg.iter()
                    .cloned()
                    .chain(conditions(&included.attrs))
                    .collect(),
            ));
        }
        let Item::Mod(declared) = item else { continue };
        if (!include_tests && test_only(&declared.attrs)) || (every_build && gated(&declared.attrs))
        {
            continue;
        }
        let name = declared.ident.to_string();
        let child = format!("{module}::{name}");
        let mut cfg: Vec<String> = cfg
            .iter()
            .cloned()
            .chain(conditions(&declared.attrs))
            .collect();
        let explicit = declared.attrs.iter().find_map(|attr| match &attr.meta {
            syn::Meta::NameValue(value) if attr.path().is_ident("path") => match &value.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(path),
                    ..
                }) => Some(path.value()),
                _ => None,
            },
            _ => None,
        });
        // `#[cfg_attr(unix, path = "a/unix.rs")]`: each target's file, under its condition.
        let per_target: Vec<(syn::Meta, String)> = declared
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("cfg_attr"))
            .filter_map(|attr| {
                let args = attr
                    .parse_args_with(
                        syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                    )
                    .ok()?;
                let mut args = args.into_iter();
                let condition = args.next()?;
                let path = args.find_map(|meta| match meta {
                    syn::Meta::NameValue(value) if value.path.is_ident("path") => {
                        match value.value {
                            syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(path),
                                ..
                            }) => Some(path.value()),
                            _ => None,
                        }
                    }
                    _ => None,
                })?;
                (constant_cfg(&condition) != Some(false)).then_some((condition, path))
            })
            .collect();
        if declared.content.is_none() && explicit.is_none() && !per_target.is_empty() {
            for (condition, relative) in &per_target {
                let file = here.join(relative);
                let dir = file
                    .parent()
                    .expect("a module file has a folder")
                    .to_owned();
                let mut cfg = cfg.clone();
                if constant_cfg(condition) != Some(true) {
                    cfg.push(condition.to_token_stream().to_string());
                }
                pending.push((child.clone(), file, dir, cfg));
            }
            if per_target
                .iter()
                .any(|(condition, _)| constant_cfg(condition) == Some(true))
            {
                continue;
            }
            let overrides: Vec<_> = per_target
                .iter()
                .map(|(condition, _)| condition.to_token_stream().to_string())
                .collect();
            cfg.push(format!("not(any({}))", overrides.join(", ")));
        }
        if let Some((_, inner)) = &declared.content {
            // An inline module's children live in its folder, named by its own `#[path]` if any.
            let inner_dir = dir.join(explicit.as_deref().unwrap_or(&name));
            children(
                &child,
                inner,
                &inner_dir,
                &inner_dir,
                include_directory,
                &cfg,
                every_build,
                include_tests,
                pending,
            );
            continue;
        }
        let (file, child_dir) = match explicit {
            Some(relative) => {
                let file = here.join(relative);
                let dir = file
                    .parent()
                    .expect("a module file has a folder")
                    .to_owned();
                (file, dir)
            }
            None if dir.join(format!("{name}.rs")).is_file() => {
                (dir.join(format!("{name}.rs")), dir.join(&name))
            }
            None => (dir.join(&name).join("mod.rs"), dir.join(&name)),
        };
        pending.push((child, file, child_dir, cfg));
    }
}

/// Fold cfg predicates that are independent of the target and feature set.
fn constant_cfg(meta: &syn::Meta) -> Option<bool> {
    let syn::Meta::List(list) = meta else {
        return None;
    };
    let args = list
        .parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
        .ok()?;
    if list.path.is_ident("not") {
        return (args.len() == 1)
            .then(|| constant_cfg(&args[0]))
            .flatten()
            .map(|value| !value);
    }
    let all = list.path.is_ident("all");
    if !all && !list.path.is_ident("any") {
        return None;
    }
    let mut result = Some(all);
    for arg in &args {
        match constant_cfg(arg) {
            Some(value) if value != all => return Some(value),
            None => result = None,
            _ => {}
        }
    }
    result
}

/// Whether `attrs` hold a `cfg` (or `cfg_attr`): the item is compiled only in some builds.
pub fn gated(attrs: &[syn::Attribute]) -> bool {
    attrs
        .iter()
        .any(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_does_not_hide_other_paths_to_the_same_module_file() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::write(
            root.join("lib.rs"),
            r#"
            #[path = "shared.rs"] mod first;
            #[path = "shared.rs"] mod second;
        "#,
        )
        .unwrap();
        fs::write(
            root.join("shared.rs"),
            r#"
            #[cfg(any())]
            #[path = "./lib.rs"]
            mod never;
        "#,
        )
        .unwrap();
        let mut reads = 0;
        let files = walk_module_files(
            "library".into(),
            root.join("lib.rs"),
            root.into(),
            false,
            false,
            |_, source| {
                reads += 1;
                assert!(reads <= 3, "the walker revisited an ancestor");
                syn::parse_file(source).map_err(|e| e.to_string())
            },
        )
        .unwrap();
        let mut modules: Vec<_> = files.iter().map(|file| file.module.as_str()).collect();
        modules.sort_unstable();
        assert_eq!(modules, ["library", "library::first", "library::second"]);
    }

    #[test]
    fn an_unconditional_path_override_skips_the_default_file() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::write(
            root.join("lib.rs"),
            r#"
            #[cfg_attr(all(), path = "real.rs")]
            mod platform;
        "#,
        )
        .unwrap();
        fs::write(root.join("real.rs"), "").unwrap();
        fs::write(root.join("platform.rs"), "not valid Rust!").unwrap();
        let files = walk_module_files(
            "library".into(),
            root.join("lib.rs"),
            root.into(),
            false,
            false,
            |_, source| syn::parse_file(source).map_err(|e| e.to_string()),
        )
        .unwrap();
        assert_eq!(
            files
                .iter()
                .map(|file| file.path.as_path())
                .collect::<Vec<_>>(),
            [root.join("lib.rs"), root.join("real.rs")],
        );
    }

    #[test]
    fn conditional_paths_keep_the_default_module_and_its_children() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("platform")).unwrap();
        for (path, source) in [
            (
                "lib.rs",
                r#"
                #[cfg(feature = "platform")]
                #[cfg_attr(unix, path = "unix.rs")]
                #[cfg_attr(windows, path = "windows.rs")]
                mod platform;
                "#,
            ),
            ("unix.rs", ""),
            ("windows.rs", ""),
            ("platform/mod.rs", "mod child;"),
            ("platform/child.rs", ""),
        ] {
            fs::write(root.join(path), source).unwrap();
        }
        let files = walk_module_files(
            "library".into(),
            root.join("lib.rs"),
            root.into(),
            false,
            false,
            |_, source| syn::parse_file(source).map_err(|e| e.to_string()),
        )
        .unwrap();
        let platform = r#"feature = "platform""#;
        let fallback = "not(any(unix, windows))";
        assert_eq!(
            files
                .iter()
                .map(|file| (
                    file.path.strip_prefix(root).unwrap(),
                    file.module.as_str(),
                    file.cfg.iter().map(String::as_str).collect::<Vec<_>>(),
                ))
                .collect::<Vec<_>>(),
            [
                (Path::new("lib.rs"), "library", vec![]),
                (
                    Path::new("platform/child.rs"),
                    "library::platform::child",
                    vec![platform, fallback],
                ),
                (
                    Path::new("platform/mod.rs"),
                    "library::platform",
                    vec![platform, fallback],
                ),
                (
                    Path::new("unix.rs"),
                    "library::platform",
                    vec![platform, "unix"],
                ),
                (
                    Path::new("windows.rs"),
                    "library::platform",
                    vec![platform, "windows"],
                ),
            ]
        );
    }
}
