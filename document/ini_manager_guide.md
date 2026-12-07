# INI Manager 使い方ガイド (`src/libs/ini_manager.rs`)

`IniFile` は、他の Rust プロジェクトへコピーして使うことを想定した INI ファイルの読み書きライブラリです。セクション、`key=value` 形式のエントリ、型を指定した読み込み、および明示的なファイル保存に対応しています。

## セットアップ

`ini_manager.rs` を `src/libs/` にコピーし、`src/libs/mod.rs` から公開します。

```rust
pub mod ini_manager;
```

このモジュールはエラー型として `thiserror = "2.0"` を使用します。INI 専用の外部クレート（依存関係）は必要ありません。

## 使用例

```rust
use libs::ini_manager::IniFile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = IniFile::load("config.ini")?;

    let host = config.get("server", "host").unwrap_or("127.0.0.1");
    let port: u16 = config.get_as("server", "port")?.unwrap_or(8080);
    println!("Listening on {host}:{port}");

    config.set("server", "port", "9090")?;
    config.save()?;
    Ok(())
}
```

新しいファイルを作成する場合は、保存先のパスを指定して空のドキュメントを生成します。

```rust
let mut config = IniFile::new("config.ini");
config.set("server", "host", "127.0.0.1")?;
config.set("server", "port", "8080")?;
config.save()?;
```

## サポートされているフォーマット

```ini
; ; または # で始まる行はコメントとして扱われます
[server]
host=127.0.0.1
port=8080
```

出力（レンダリング）時には、セクションとキーの元の順序が保持されます。重複するセクションは統合され、同じキーが繰り返し指定された場合は前の値が上書きされます。セクション名、キー、および値の前後の空白はトリム（削除）されます。値の中に `=` を含めることは可能ですが、複数行の値や行末コメント（インラインコメント）はサポートされていません。`render()` はシリアライズされた文字列を返し、`save_to(path)` は指定したパスへ内容を書き込みます。

## INI Manager Usage Guide (`src/libs/ini_manager.rs`)

`IniFile` is an INI reader and writer intended to be copied into other Rust
projects. It supports sections, `key=value` entries, typed reads, and explicit
persistence.

## Setup

Copy `ini_manager.rs` into `src/libs/` and expose it from `src/libs/mod.rs`:

```rust
pub mod ini_manager;
```

The module uses `thiserror = "2.0"` for its error type. It does not require an
INI-specific dependency.

## Example

```rust
use libs::ini_manager::IniFile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = IniFile::load("config.ini")?;

    let host = config.get("server", "host").unwrap_or("127.0.0.1");
    let port: u16 = config.get_as("server", "port")?.unwrap_or(8080);
    println!("Listening on {host}:{port}");

    config.set("server", "port", "9090")?;
    config.save()?;
    Ok(())
}
```

To create a new file, construct an empty document with its destination path:

```rust
let mut config = IniFile::new("config.ini");
config.set("server", "host", "127.0.0.1")?;
config.set("server", "port", "8080")?;
config.save()?;
```

## Supported format

```ini
; Lines starting with ; or # are comments
[server]
host=127.0.0.1
port=8080
```

Sections and keys retain their original order when rendered. Duplicate sections
are merged, and a repeated key replaces its earlier value. Whitespace around
section names, keys, and values is trimmed. Values may contain `=`; multiline
values and inline comments are not supported. `render()` returns the serialized
contents, and `save_to(path)` writes them to an explicit path.
