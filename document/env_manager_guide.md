# Env Manager 使い方ガイド (`src/libs/env_manager.rs`)

このガイドでは、任意のRustプロジェクトへ `EnvStore`（`env_manager.rs`）を組み込み、`.env` の読み込み・自動生成・型安全な値取得を行う方法を説明します。

## ディレクトリ構成

```text
your_project/
├── Cargo.toml
├── README.md
├── .env                      # 自動生成・補完される環境変数ファイル
├── document/
│   ├── updater.md
│   └── env_manager.md        # 本ドキュメント
└── src/
    ├── main.rs               # 利用例
    └── libs/
        ├── mod.rs            # env_managerモジュールを公開
        └── env_manager.rs    # .env管理本体
```

## 依存関係 (`Cargo.toml`)

```toml
[package]
name = "your_project"
version = "0.1.0"
edition = "2021"

[dependencies]
thiserror = "2.0"
```

## 基本的な使い方 (`src/main.rs`)

```rust
mod libs;

use libs::env_manager::{EnvEntryDef, EnvOptions, EnvStore};

fn main() {
    // 1. プロジェクトごとにキー名・デフォルト値・説明コメントを自由に定義する
    let definitions = vec![
        EnvEntryDef::new("APP_NAME", "MyRustApp")
            .with_description("Application display name")
            .with_required(true),
        EnvEntryDef::new("SERVER_PORT", "8080")
            .with_description("HTTP server listening port"),
        EnvEntryDef::new("DEBUG_MODE", "false")
            .with_description("Enable verbose debug logging"),
        EnvEntryDef::new("API_KEY", "")
            .with_description("External API token (leave empty if unused)"),
    ];

    // 2. .env を読み込み（存在しなければ生成、不足キーがあれば末尾に追記）
    let options = EnvOptions::default();
    let store = match EnvStore::load_or_create(".env", &definitions, &options) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[Warning] Failed to load .env: {}", e);
            EnvStore::default()
        }
    };

    // 3. 文字列または任意の型に変換して値を取得する
    let app_name = store.get("APP_NAME").unwrap_or("MyRustApp");
    let port: u16 = store.get_as("SERVER_PORT").ok().flatten().unwrap_or(8080);
    let debug: bool = store.get_as("DEBUG_MODE").ok().flatten().unwrap_or(false);

    println!("APP_NAME={}, SERVER_PORT={}, DEBUG_MODE={}", app_name, port, debug);
}
```

## 自動生成される `.env` の例

```env
# Auto-generated environment configuration

# Application display name
# Required: true
APP_NAME=MyRustApp

# HTTP server listening port
SERVER_PORT=8080

# Enable verbose debug logging
DEBUG_MODE=false

# External API token (leave empty if unused)
API_KEY=""
```

## スキーマ定義オプション (`EnvEntryDef`)

* `EnvEntryDef::new(key, default_value)`: 環境変数キー名とデフォルト値を指定して項目を作成します。
* `.with_description(desc)`: `.env` 生成・追記時にキーの直前へ出力される説明コメントを設定します（複数行対応）。
* `.with_required(true)`: 値が空の場合に必須キー不足として検知します。
* `.with_override_existing(true)`: OSや親プロセス側ですでに同名の環境変数が設定されている場合でも `.env` の値で上書きします（デフォルトは `false` で既存環境変数を優先）。

## 動作オプション (`EnvOptions`)

* `create_if_missing`（デフォルト: `true`）: `.env` が存在しない場合に自動生成します。
* `append_missing_keys`（デフォルト: `true`）: 既存の `.env` に定義済みキーが不足している場合、既存の設定を壊さずに末尾へ追記します。
* `strict_mode`（デフォルト: `false`）: `false` の場合は不正な行や必須キー不足があっても警告を出して処理を継続します。`true` にするとエラーを返して停止します。
* `export_to_process_env`（デフォルト: `true`）: 読み込んだ値を `std::env` に反映し、`std::env::var` からも参照できるようにします。
* `backup_on_write`（デフォルト: `true`）: ファイル生成・追記・保存の前に `<path>.bak` へバックアップを作成し、一時ファイル経由でアトミックに書き込みます。

---

# Env Manager Usage Guide (`src/libs/env_manager.rs`) [English]

This guide explains how to integrate `EnvStore` (`env_manager.rs`) into any Rust project to load, auto-generate, and type-safely read `.env` files.

## Directory Layout

```text
your_project/
├── Cargo.toml
├── README.md
├── .env                      # Auto-generated and backfilled environment file
├── document/
│   ├── updater.md
│   └── env_manager.md        # This guide
└── src/
    ├── main.rs               # Usage example
    └── libs/
        ├── mod.rs            # Exposes the env_manager module
        └── env_manager.rs    # Core .env manager implementation
```

## Dependencies (`Cargo.toml`)

```toml
[package]
name = "your_project"
version = "0.1.0"
edition = "2021"

[dependencies]
thiserror = "2.0"
```

## Basic Usage (`src/main.rs`)

```rust
mod libs;

use libs::env_manager::{EnvEntryDef, EnvOptions, EnvStore};

fn main() {
    // 1. Define custom keys, default values, and comments per project
    let definitions = vec![
        EnvEntryDef::new("APP_NAME", "MyRustApp")
            .with_description("Application display name")
            .with_required(true),
        EnvEntryDef::new("SERVER_PORT", "8080")
            .with_description("HTTP server listening port"),
        EnvEntryDef::new("DEBUG_MODE", "false")
            .with_description("Enable verbose debug logging"),
        EnvEntryDef::new("API_KEY", "")
            .with_description("External API token (leave empty if unused)"),
    ];

    // 2. Load .env (creates it if missing, appends any newly added keys)
    let options = EnvOptions::default();
    let store = match EnvStore::load_or_create(".env", &definitions, &options) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[Warning] Failed to load .env: {}", e);
            EnvStore::default()
        }
    };

    // 3. Retrieve values as strings or parsed into target types
    let app_name = store.get("APP_NAME").unwrap_or("MyRustApp");
    let port: u16 = store.get_as("SERVER_PORT").ok().flatten().unwrap_or(8080);
    let debug: bool = store.get_as("DEBUG_MODE").ok().flatten().unwrap_or(false);

    println!("APP_NAME={}, SERVER_PORT={}, DEBUG_MODE={}", app_name, port, debug);
}
```

## Auto-Generated `.env` Example

```env
# Auto-generated environment configuration

# Application display name
# Required: true
APP_NAME=MyRustApp

# HTTP server listening port
SERVER_PORT=8080

# Enable verbose debug logging
DEBUG_MODE=false

# External API token (leave empty if unused)
API_KEY=""
```

## Schema Definition Options (`EnvEntryDef`)

* `EnvEntryDef::new(key, default_value)`: Creates an entry definition with a custom key name and default value.
* `.with_description(desc)`: Sets descriptive comments written above the key when generating or appending `.env` entries (supports multi-line text).
* `.with_required(true)`: Flags the key as required if its value is empty.
* `.with_override_existing(true)`: Overrides already-set process environment variables with the `.env` value (defaults to `false`, preserving pre-existing environment variables).

## Runtime Options (`EnvOptions`)

* `create_if_missing` (default: `true`): Automatically generates `.env` if it does not exist.
* `append_missing_keys` (default: `true`): Appends newly defined keys to an existing `.env` file without overwriting user values.
* `strict_mode` (default: `false`): When `false`, logs warnings for malformed lines or missing required keys and continues; when `true`, returns an error.
* `export_to_process_env` (default: `true`): Exports loaded values into `std::env` so `std::env::var` can read them.
* `backup_on_write` (default: `true`): Creates a `<path>.bak` backup before writing and performs atomic replacement via a temporary file.