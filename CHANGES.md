# What was changed in the original

FolderFinch starts from rustyfiles 1.3.5 (tag `v1.3.5`, 28 December 2026). These are all the files that differ from it.

## New

- `crates/quickmenu`: the right-click menu, 23 files
- `THIRD-PARTY-LICENSES.txt`
- `crates/rf-app/assets/explorer-preset.toml`
- `crates/rf-app/assets/third-party-licenses.txt`
- `crates/rf-app/src/explorer_sidebar.rs`
- `crates/rf-app/src/own_install.rs`
- `crates/rf-app/src/own_menu.rs`

## Changed

| File | Lines added | Lines removed |
| --- | ---: | ---: |
| `Cargo.lock` | 8 | 0 |
| `Cargo.toml` | 3 | 1 |
| `crates/rf-app/Cargo.toml` | 1 | 0 |
| `crates/rf-app/assets/rustyfiles.ico` | picture |  |
| `crates/rf-app/build.rs` | 1 | 1 |
| `crates/rf-app/rustyfiles.rc` | 5 | 5 |
| `crates/rf-app/src/addons_page.rs` | 5 | 0 |
| `crates/rf-app/src/bench_view.rs` | 3 | 30 |
| `crates/rf-app/src/conflict_dialog.rs` | 9 | 1 |
| `crates/rf-app/src/ctx_menu.rs` | 4 | 0 |
| `crates/rf-app/src/folder_view.rs` | 42 | 2 |
| `crates/rf-app/src/i18n_en.rs` | 218 | 218 |
| `crates/rf-app/src/installer.rs` | 18 | 3 |
| `crates/rf-app/src/lib.rs` | 18 | 0 |
| `crates/rf-app/src/ops.rs` | 59 | 10 |
| `crates/rf-app/src/places.rs` | 2 | 1 |
| `crates/rf-app/src/prompt.rs` | 2 | 2 |
| `crates/rf-app/src/settings_overview.rs` | 1 | 1 |
| `crates/rf-app/src/settings_spec.rs` | 1 | 0 |
| `crates/rf-app/src/settings_view.rs` | 58 | 113 |
| `crates/rf-app/src/shellless.rs` | 25 | 0 |
| `crates/rf-app/src/sidebar_tree.rs` | 8 | 5 |
| `crates/rf-app/src/status_center.rs` | 1 | 1 |
| `crates/rf-app/src/theme.rs` | 54 | 7 |
| `crates/rf-app/src/workspace.rs` | 30 | 12 |
| `crates/rf-core/src/format.rs` | 2 | 0 |
| `crates/rf-settings/src/lib.rs` | 10 | 2 |
| `crates/rf-win/src/clipboard.rs` | 5 | 1 |
| `crates/rf-win/src/default_fm.rs` | 50 | 50 |
| `crates/rf-win/src/default_fm_undo.rs` | 9 | 7 |
| `crates/rf-win/src/dialogs.rs` | 2 | 2 |
| `crates/rf-win/src/fastcopy.rs` | 327 | 37 |
| `crates/rf-win/src/portable.rs` | 1 | 1 |
| `crates/rf-win/src/single_instance.rs` | 1 | 1 |
| `crates/rf-win/src/taskbar_autohide.rs` | 1 | 1 |
| `crates/rf-app/locales/*.json` | 47 languages | the program's name in the texts, and in Slovak some words of File Explorer |

## Left out

The macOS app (`macos`, `crates/rf-mac`), the original's documentation, its themes, packaging and automation on GitHub.
