# Updater 使い方ガイド (`src/libs/updater.rs`)

このガイドでは、Rustプロジェクトへ `Updater` モジュールを組み込み、設定・運用する方法を説明します。

## ディレクトリ構成

```text
your_project/
├── Cargo.toml
├── README.md
├── updater.toml              # 開発用の設定例
├── document/
│   └── updater.md            # 本ドキュメント
└── src/
    ├── main.rs               # エントリーポイントの利用例
    └── libs/
        ├── mod.rs            # updaterモジュールを公開
        └── updater.rs        # アップデーター本体
```

## 依存関係 (`Cargo.toml`)

外部クレートやRustエディション設定が正しく解決されるよう、単体ファイルへの `rustc` 直叩きではなく Cargo（`cargo run` / `cargo build`）を使用してください。

```toml
[package]
name = "your_project"
version = "0.1.0"
edition = "2021"

[dependencies]
tokio = { version = "1", features = ["full"] }
reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls", "stream"] }
serde = { version = "1", features = ["derive"] }
toml = "0.8"
toml_edit = "0.22"
semver = "1.0"
sha2 = "0.10"
hex = "0.4"
self-replace = "1.5"
thiserror = "2.0"
```

## 基本的な組み込み例 (`src/main.rs`)

```rust
mod libs;

use libs::updater::{cli_confirm_prompt, Updater};

#[tokio::main]
async fn main() {
    let mut updater = Updater::load_or_init("updater.toml");

    println!(
        "Checking for updates... (current: v{})",
        updater.config.github.current_version
    );

    match updater.check_for_update().await {
        Ok(Some(release)) => {
            println!("New version found: {}", release.tag_name);
            if let Some(notes) = &release.body {
                if !notes.trim().is_empty() {
                    println!("--- Release Notes ---\n{}\n---------------------", notes);
                }
            }

            match updater.apply_update(&release, cli_confirm_prompt).await {
                Ok(true) => {
                    println!("Update completed! Please restart to apply the new version.");
                }
                Ok(false) => {
                    println!("Update was not applied. Continuing with the current version.");
                }
                Err(e) => {
                    eprintln!("[Warning] Failed while applying update: {}", e);
                }
            }
        }
        Ok(None) => {
            println!("You are on the latest version.");
        }
        Err(e) => {
            eprintln!("[Warning] Failed while checking for updates: {}", e);
        }
    }

    println!("Running main application...");
}
```

## 設定ファイル (`updater.toml`)

アプリの更新設定ファイルは実行ファイル内ではなく、Windowsでは `%APPDATA%\ImageConverter\updater.toml` に自動生成されます。以前のバージョンで実行ファイルの隣、またはカレントディレクトリに `updater.toml` が存在する場合は、初回起動時にこの場所へ移行します。開発用に `Updater::load_or_init` へ任意のパスを渡す場合は、そのパスに初期ファイルが生成されます。

```toml
# GitHub repository and release settings
[github]
# GitHub repository owner (username or organization)
owner = "your-username"
# GitHub repository name
repo = "your-repo"
# Current application version (e.g. "0.1.0")
current_version = "0.1.0"
# Include pre-release versions when checking updates
include_prerelease = false
# Target binary asset filename pattern to download
asset_name_pattern = "app-windows-x86_64.exe"

# Updater runtime behavior settings
[behavior]
# Require and verify a matching .sha256 checksum asset
require_checksum = true
# Create a .bak backup of the current binary before replacing it
backup_binary = true
# Continue running without aborting on non-fatal or partial errors
continue_on_error = true

# Protected configuration files merged item-by-item with user confirmation
[[protected_configs]]
# Local path of the configuration file to protect
local_path = "config.toml"
# Asset filename of the latest default template in GitHub Releases
remote_asset_name = "config.default.toml"
```

### 主な設定項目

- `github.owner` / `github.repo`: 対象のGitHubリポジトリを指定します。初期値（`"your-username"` / `"your-repo"`）のままの場合は警告を出して更新確認をスキップします。
- `github.current_version`: 現在のSemVerバージョン（比較時に先頭の `v` は自動的に除去されます）。
- `github.include_prerelease`: `true` にするとプレリリース版も更新対象に含めます。
- `github.github_token`: プライベートリポジトリへのアクセスやGitHub APIのレート制限緩和に使用する任意のトークンです。
- `github.asset_name_pattern`: リリースアセットの中から対象バイナリを特定するためのファイル名パターンです。
- `behavior.require_checksum`: `true` の場合、リリースアセットに `<asset_name>.sha256` が含まれていることを必須とします。
- `behavior.backup_binary`: `true` の場合、バイナリ置換前に現在の実行ファイルを `<exe>.bak` としてバックアップします。
- `behavior.continue_on_error`: `true` の場合、非致命的なエラーや部分的な失敗が起きても警告を出力してアプリケーションを継続します。
- `protected_configs`: 保護したいローカル設定ファイルと、それに対応するリモートテンプレートのアセット名を定義します。

## GitHub Releases のアセット構成

リリース（例: `v0.2.0`）を公開する際は、以下のアセットを添付してください。

1. **アプリケーションバイナリ**: 例 `app-windows-x86_64.exe` または `app-linux-x86_64`
2. **SHA-256 チェックサムファイル**: `<バイナリアセット名>.sha256`（例: `app-windows-x86_64.exe.sha256`、先頭に16進数ハッシュ値を記載）
3. **デフォルト設定テンプレート**（任意）: `remote_asset_name` と一致するファイル名（例: `config.default.toml`）

## 保護設定ファイルのマージ挙動

- 既存のローカルTOMLファイルを変更する前に、必ず `<local_path>.bak` へバックアップを作成します。
- `toml_edit` を使用してテーブルを再帰的に走査するため、既存のコメントや書式が維持されます。
- **新規追加されたキー**や**値が変更されたキー**ごとに確認コールバック（`ConfigDiffItem`）が呼ばれ、1項目ずつ適用（`y` / `yes`）または現状維持を選択できます。
- GUIアプリなどCLI以外で利用する場合は、`cli_confirm_prompt` の代わりに独自のクロージャ `|file_name, diff| -> bool` を渡してください。

---

# Updater Usage Guide (`src/libs/updater.rs`) [English]

This guide explains how to integrate, configure, and operate the `Updater` module in Rust projects.

## Directory Layout

```text
your_project/
├── Cargo.toml
├── README.md
├── updater.toml              # Auto-generated updater configuration
├── document/
│   └── updater.md            # This guide
└── src/
    ├── main.rs               # Application entry point example
    └── libs/
        ├── mod.rs            # Exposes the updater module
        └── updater.rs        # Core updater implementation
```

## Dependencies (`Cargo.toml`)

Use Cargo (`cargo run` / `cargo build`) rather than invoking `rustc` directly on individual source files so crates and Rust edition settings are resolved properly.

```toml
[package]
name = "your_project"
version = "0.1.0"
edition = "2021"

[dependencies]
tokio = { version = "1", features = ["full"] }
reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls", "stream"] }
serde = { version = "1", features = ["derive"] }
toml = "0.8"
toml_edit = "0.22"
semver = "1.0"
sha2 = "0.10"
hex = "0.4"
self-replace = "1.5"
thiserror = "2.0"
```

## Basic Integration (`src/main.rs`)

```rust
mod libs;

use libs::updater::{cli_confirm_prompt, Updater};

#[tokio::main]
async fn main() {
    let mut updater = Updater::load_or_init("updater.toml");

    println!(
        "Checking for updates... (current: v{})",
        updater.config.github.current_version
    );

    match updater.check_for_update().await {
        Ok(Some(release)) => {
            println!("New version found: {}", release.tag_name);
            if let Some(notes) = &release.body {
                if !notes.trim().is_empty() {
                    println!("--- Release Notes ---\n{}\n---------------------", notes);
                }
            }

            match updater.apply_update(&release, cli_confirm_prompt).await {
                Ok(true) => {
                    println!("Update completed! Please restart to apply the new version.");
                }
                Ok(false) => {
                    println!("Update was not applied. Continuing with the current version.");
                }
                Err(e) => {
                    eprintln!("[Warning] Failed while applying update: {}", e);
                }
            }
        }
        Ok(None) => {
            println!("You are on the latest version.");
        }
        Err(e) => {
            eprintln!("[Warning] Failed while checking for updates: {}", e);
        }
    }

    println!("Running main application...");
}
```

## Configuration (`updater.toml`)

When `updater.toml` does not exist, `Updater::load_or_init` generates it with comments:

```toml
# GitHub repository and release settings
[github]
# GitHub repository owner (username or organization)
owner = "your-username"
# GitHub repository name
repo = "your-repo"
# Current application version (e.g. "0.1.0")
current_version = "0.1.0"
# Include pre-release versions when checking updates
include_prerelease = false
# Target binary asset filename pattern to download
asset_name_pattern = "app-windows-x86_64.exe"

# Updater runtime behavior settings
[behavior]
# Require and verify a matching .sha256 checksum asset
require_checksum = true
# Create a .bak backup of the current binary before replacing it
backup_binary = true
# Continue running without aborting on non-fatal or partial errors
continue_on_error = true

# Protected configuration files merged item-by-item with user confirmation
[[protected_configs]]
# Local path of the configuration file to protect
local_path = "config.toml"
# Asset filename of the latest default template in GitHub Releases
remote_asset_name = "config.default.toml"
```

### Key Options

- `github.owner` / `github.repo`: Target GitHub repository. If left as `"your-username"` / `"your-repo"`, update checks are skipped with a warning.
- `github.current_version`: Current SemVer version (leading `v` is stripped automatically during comparison).
- `github.include_prerelease`: Set to `true` to allow pre-release versions.
- `github.github_token`: Optional token for private repositories or higher GitHub API rate limits.
- `github.asset_name_pattern`: Substring/filename used to match the target binary asset in a release.
- `behavior.require_checksum`: Requires `<asset_name>.sha256` in the release assets when `true`.
- `behavior.backup_binary`: Copies the current executable to `<exe>.bak` before replacement when `true`.
- `behavior.continue_on_error`: Logs warnings and avoids halting the application on non-fatal errors when `true`.
- `protected_configs`: Lists local config files and their corresponding remote template asset names.

## GitHub Release Asset Conventions

For full verification and config merging on a release (for example `v0.2.0`), attach:

1. **Application binary**: e.g. `app-windows-x86_64.exe` or `app-linux-x86_64`
2. **SHA-256 checksum file**: `<binary_asset_name>.sha256` (e.g. `app-windows-x86_64.exe.sha256`) containing the hex digest
3. **Default config template** (optional): e.g. `config.default.toml` matching `remote_asset_name`

## Protected Config Merging Behavior

- Before modifying an existing local TOML file, `Updater` writes a backup to `<local_path>.bak`.
- Keys are inspected recursively using `toml_edit` so existing comments and formatting are preserved.
- Each **new key** or **changed value** is passed to the confirmation callback (`ConfigDiffItem`), allowing you to approve (`y` / `yes`) or keep existing values item by item.
- For GUI or non-CLI apps, pass a custom closure `|file_name, diff| -> bool` instead of `cli_confirm_prompt`.
