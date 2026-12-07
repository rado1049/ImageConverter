#![allow(dead_code)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum EnvError {
    #[error("File I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("Invalid .env line at {line_number}: {content}")]
    InvalidLine { line_number: usize, content: String },
    #[error("Missing required environment key: {0}")]
    MissingRequiredKey(String),
    #[error("Failed to parse key '{key}' with value '{value}': {reason}")]
    ParseValue {
        key: String,
        value: String,
        reason: String,
    },
}

// .env の1項目を定義するスキーマ構造体（キー名・初期値・説明などを自由に指定できる）
#[derive(Debug, Clone)]
pub struct EnvEntryDef {
    // 環境変数キー名（例: "SERVER_HOST", "DB_PATH" など任意）
    pub key: String,
    // ファイル未作成時や欠損キー補完時に使われるデフォルト値
    pub default_value: String,
    // .env 生成・更新時にキーの直前へ出力する説明コメント
    pub description: Option<String>,
    // 必須項目かどうか（true かつ値もデフォルトも空の場合はエラーまたは警告対象になる）
    pub required: bool,
    // すでにプロセス環境変数に存在する値を上書きするかどうか
    pub override_existing: bool,
}

impl EnvEntryDef {
    /*
    キー名とデフォルト値から基本的な EnvEntryDef を生成する関数
    */
    pub fn new(key: impl Into<String>, default_value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            default_value: default_value.into(),
            description: None,
            required: false,
            override_existing: false,
        }
    }

    /*
    項目の説明コメントを設定するビルダー関数
    */
    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    /*
    必須項目フラグを設定するビルダー関数
    */
    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /*
    既存の環境変数を上書きするかどうかを設定するビルダー関数
    */
    pub fn with_override_existing(mut self, override_existing: bool) -> Self {
        self.override_existing = override_existing;
        self
    }
}

// .env 読み込み・生成の挙動を制御するオプション構造体
#[derive(Debug, Clone)]
pub struct EnvOptions {
    // .env ファイルが存在しない場合に自動生成するか
    pub create_if_missing: bool,
    // 既存 .env に不足している定義済みキーを自動追記するか
    pub append_missing_keys: bool,
    // 不正な行や必須キー不足をエラーとして返すか（false なら警告を出して継続）
    pub strict_mode: bool,
    // 読み込んだ値を std::env にセットするか
    pub export_to_process_env: bool,
    // ファイル変更前に .bak バックアップを作成するか
    pub backup_on_write: bool,
}

/*
安全なデフォルト動作を返す EnvOptions 実装
*/
impl Default for EnvOptions {
    fn default() -> Self {
        Self {
            create_if_missing: true,
            append_missing_keys: true,
            strict_mode: false,
            export_to_process_env: true,
            backup_on_write: true,
        }
    }
}

// 読み込んだ環境変数群を保持し、高速なルックアップと型変換を提供するストア構造体
#[derive(Debug, Clone, Default)]
pub struct EnvStore {
    // 対象 .env ファイルのパス
    pub path: PathBuf,
    // キーから値への高速検索用マップ
    entries: HashMap<String, String>,
    // 定義順・出現順を保持するキー一覧
    order: Vec<String>,
}

impl EnvStore {
    /*
    指定されたパスとスキーマ定義・オプションをもとに .env を読み込み、
    必要に応じて生成または不足キーの補完を行うメイン関数
    */
    pub fn load_or_create(
        path: impl AsRef<Path>,
        definitions: &[EnvEntryDef],
        options: &EnvOptions,
    ) -> Result<Self, EnvError> {
        let env_path = path.as_ref().to_path_buf();
        let mut store = Self {
            path: env_path.clone(),
            entries: HashMap::with_capacity(definitions.len().max(8)),
            order: Vec::with_capacity(definitions.len().max(8)),
        };

        // 定義順を先に登録しておく
        for def in definitions {
            if !store.entries.contains_key(&def.key) {
                store.order.push(def.key.clone());
            }
        }

        if !env_path.exists() {
            if options.create_if_missing {
                let content = Self::render_env_content(definitions, &HashMap::new());
                Self::write_atomic(&env_path, &content, options.backup_on_write)?;
            }

            // ファイル新規作成時は定義されたデフォルト値をストアへ格納する
            for def in definitions {
                store.insert_entry(def.key.clone(), def.default_value.clone());
            }
        } else {
            // 既存ファイルを読み込んで行単位でパースする
            let raw = fs::read_to_string(&env_path)?;
            let mut missing_defs: Vec<&EnvEntryDef> = Vec::new();

            for (idx, raw_line) in raw.lines().enumerate() {
                let line_number = idx + 1;
                match Self::parse_line(raw_line, line_number) {
                    Ok(Some((key, val))) => {
                        store.insert_entry(key, val);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        if options.strict_mode {
                            return Err(err);
                        }
                        eprintln!("[Warning] {}", err);
                    }
                }
            }

            // 定義済みキーのうちファイル内に存在しないものを抽出する
            for def in definitions {
                if !store.entries.contains_key(&def.key) {
                    store.insert_entry(def.key.clone(), def.default_value.clone());
                    missing_defs.push(def);
                }
            }

            // 不足キーがある場合は既存の値を保持したまま追記する
            if options.append_missing_keys && !missing_defs.is_empty() {
                let updated = Self::append_missing_to_existing(&raw, &missing_defs);
                Self::write_atomic(&env_path, &updated, options.backup_on_write)?;
            }
        }

        // 必須キーのチェックを行う
        for def in definitions {
            if def.required {
                let current_val = store.entries.get(&def.key).map(|s| s.trim()).unwrap_or("");
                if current_val.is_empty() {
                    let err = EnvError::MissingRequiredKey(def.key.clone());
                    if options.strict_mode {
                        return Err(err);
                    }
                    eprintln!("[Warning] {}", err);
                }
            }
        }

        // 必要に応じてプロセス環境変数へ反映する
        if options.export_to_process_env {
            store.apply_to_process_env(definitions);
        }

        Ok(store)
    }

    /*
    ストア内部のマップと順序リストへキーと値を登録する内部ヘルパー関数
    */
    fn insert_entry(&mut self, key: String, value: String) {
        if !self.entries.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.entries.insert(key, value);
    }

    /*
    ストア内の値をプロセス環境変数（std::env）へ反映する関数
    */
    pub fn apply_to_process_env(&self, definitions: &[EnvEntryDef]) {
        // 定義ごとの override_existing 設定を高速参照できるようマップ化する
        let override_map: HashMap<&str, bool> = definitions
            .iter()
            .map(|d| (d.key.as_str(), d.override_existing))
            .collect();

        for (key, val) in &self.entries {
            let allow_override = override_map.get(key.as_str()).copied().unwrap_or(false);
            let already_exists = std::env::var_os(key).is_some();

            if allow_override || !already_exists {
                // Rust 2021/2024 での環境変数設定（シングルスレッド初期化時を想定）
                unsafe {
                    std::env::set_var(key, val);
                }
            }
        }
    }

    /*
    .env の1行を解析して (キー, 値) を返す関数。
    空行・コメント行は Ok(None) を返し、export 接頭辞・引用符・エスケープを処理する。
    */
    pub fn parse_line(
        raw_line: &str,
        line_number: usize,
    ) -> Result<Option<(String, String)>, EnvError> {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Ok(None);
        }

        // 先頭に "export " が付いていれば取り除く
        let body = trimmed
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(trimmed);

        let eq_pos = match body.find('=') {
            Some(pos) => pos,
            None => {
                return Err(EnvError::InvalidLine {
                    line_number,
                    content: raw_line.to_string(),
                });
            }
        };

        let key = body[..eq_pos].trim();
        if key.is_empty() || !Self::is_valid_key(key) {
            return Err(EnvError::InvalidLine {
                line_number,
                content: raw_line.to_string(),
            });
        }

        let raw_val = body[eq_pos + 1..].trim_start();
        let parsed_val = Self::parse_value_token(raw_val, line_number, raw_line)?;

        Ok(Some((key.to_string(), parsed_val)))
    }

    /*
    環境変数キーとして妥当な文字（英数字・アンダースコア・ドット・ハイフン）か判定する関数
    */
    fn is_valid_key(key: &str) -> bool {
        !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    }

    /*
    '=' より後ろの値部分を解析し、ダブルクォート・シングルクォート・非引用符の
    エスケープやインラインコメントを適切に処理する関数
    */
    fn parse_value_token(
        input: &str,
        line_number: usize,
        raw_line: &str,
    ) -> Result<String, EnvError> {
        if input.is_empty() {
            return Ok(String::new());
        }

        // ダブルクォートで始まる場合
        if let Some(after_open) = input.strip_prefix('"') {
            let mut out = String::with_capacity(after_open.len());
            let mut chars = after_open.chars();
            let mut closed = false;

            while let Some(ch) = chars.next() {
                match ch {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some('\\') => out.push('\\'),
                        Some('"') => out.push('"'),
                        Some('$') => out.push('$'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => {
                            return Err(EnvError::InvalidLine {
                                line_number,
                                content: raw_line.to_string(),
                            });
                        }
                    },
                    _ => out.push(ch),
                }
            }

            if !closed {
                return Err(EnvError::InvalidLine {
                    line_number,
                    content: raw_line.to_string(),
                });
            }

            return Ok(out);
        }

        // シングルクォートで始まる場合（エスケープ展開せずリテラルとして扱う）
        if let Some(after_open) = input.strip_prefix('\'') {
            if let Some(end_idx) = after_open.find('\'') {
                return Ok(after_open[..end_idx].to_string());
            } else {
                return Err(EnvError::InvalidLine {
                    line_number,
                    content: raw_line.to_string(),
                });
            }
        }

        // 引用符なしの場合は空白前の '#' 以降をインラインコメントとして切り落とす
        let without_comment = match input.find(" #") {
            Some(idx) => &input[..idx],
            None => {
                if input.starts_with('#') {
                    ""
                } else {
                    input
                }
            }
        };

        Ok(without_comment.trim().to_string())
    }

    /*
    スキーマ定義と既存値マップから、説明コメント付きの .env 文字列を生成する関数
    */
    pub fn render_env_content(
        definitions: &[EnvEntryDef],
        existing: &HashMap<String, String>,
    ) -> String {
        let mut buf = String::new();
        let _ = writeln!(buf, "# Auto-generated environment configuration");

        for def in definitions {
            let _ = writeln!(buf);
            if let Some(ref desc) = def.description {
                // 複数行説明にも対応し、各行に '#' を付与する
                for line in desc.lines() {
                    let _ = writeln!(buf, "# {}", line);
                }
            }
            if def.required {
                let _ = writeln!(buf, "# Required: true");
            }

            let val = existing.get(&def.key).unwrap_or(&def.default_value);
            let formatted = Self::format_env_value(val);
            let _ = writeln!(buf, "{}={}", def.key, formatted);
        }

        buf
    }

    /*
    既存 .env の末尾に、不足している定義済みキーを説明コメント付きで追記する関数
    */
    fn append_missing_to_existing(existing_raw: &str, missing_defs: &[&EnvEntryDef]) -> String {
        let mut buf = existing_raw.to_string();
        if !buf.ends_with('\n') && !buf.is_empty() {
            buf.push('\n');
        }
        let _ = writeln!(buf, "\n# Added missing keys");

        for def in missing_defs {
            if let Some(ref desc) = def.description {
                for line in desc.lines() {
                    let _ = writeln!(buf, "# {}", line);
                }
            }
            let formatted = Self::format_env_value(&def.default_value);
            let _ = writeln!(buf, "{}={}", def.key, formatted);
        }

        buf
    }

    /*
    改行・空白・特殊文字を含む値を安全にクォートして整形する関数
    */
    pub fn format_env_value(val: &str) -> String {
        let needs_quotes = val.is_empty()
            || val
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '#' | '"' | '\'' | '\\' | '=' | '$'));

        if !needs_quotes {
            return val.to_string();
        }

        // 改行や引用符をエスケープしてダブルクォートで囲む
        let mut escaped = String::with_capacity(val.len() + 4);
        escaped.push('"');
        for ch in val.chars() {
            match ch {
                '\\' => escaped.push_str("\\\\"),
                '"' => escaped.push_str("\\\""),
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                _ => escaped.push(ch),
            }
        }
        escaped.push('"');
        escaped
    }

    /*
    一時ファイル経由でアトミックに書き込み、必要に応じて .bak バックアップを残す関数
    */
    fn write_atomic(target_path: &Path, content: &str, backup: bool) -> Result<(), EnvError> {
        if let Some(parent) = target_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        // 既存ファイルがある場合は必要に応じてバックアップを作成する
        if backup && target_path.exists() {
            let mut bak_path = target_path.as_os_str().to_os_string();
            bak_path.push(".bak");
            let _ = fs::copy(target_path, PathBuf::from(bak_path));
        }

        // 同一ディレクトリに一時ファイルを作成して書き込み後、リネーム置換する
        let file_name = target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("env");
        let tmp_path = target_path.with_file_name(format!(".{}.tmp", file_name));

        fs::write(&tmp_path, content)?;
        fs::rename(&tmp_path, target_path)?;
        Ok(())
    }

    /*
    キーに対応する文字列値を取得する関数
    */
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /*
    キーに対応する値を指定した型（u16, bool, usize, f64 など）へパースして取得する関数
    */
    pub fn get_as<T>(&self, key: &str) -> Result<Option<T>, EnvError>
    where
        T: FromStr,
        T::Err: std::fmt::Display,
    {
        match self.entries.get(key) {
            None => Ok(None),
            Some(val) => {
                if val.trim().is_empty() {
                    return Ok(None);
                }
                val.trim()
                    .parse::<T>()
                    .map(Some)
                    .map_err(|e| EnvError::ParseValue {
                        key: key.to_string(),
                        value: val.clone(),
                        reason: e.to_string(),
                    })
            }
        }
    }

    /*
    メモリ上のストアを更新し、必要に応じてファイルへ書き戻す関数
    */
    pub fn set(
        &mut self,
        key: impl Into<String>,
        val: impl Into<String>,
        definitions: &[EnvEntryDef],
        persist: bool,
        backup: bool,
    ) -> Result<(), EnvError> {
        let k = key.into();
        let v = val.into();
        self.insert_entry(k, v);

        if persist {
            let content = Self::render_env_content(definitions, &self.entries);
            Self::write_atomic(&self.path, &content, backup)?;
        }
        Ok(())
    }

    /*
    読み込まれている全キーを定義・出現順で返す関数
    */
    pub fn keys(&self) -> &[String] {
        &self.order
    }
}
