#![allow(dead_code)]

use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue, USER_AGENT};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

static UPDATE_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Error, Debug)]
pub enum UpdaterError {
    #[error("HTTP request error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("File I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("TOML parse error: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("TOML edit error: {0}")]
    TomlEdit(#[from] toml_edit::TomlError),
    #[error("Version parse error: {0}")]
    Semver(#[from] semver::Error),
    #[error("Asset not found for target OS/architecture: {0}")]
    AssetNotFound(String),
    #[error("Checksum mismatch: expected={expected}, actual={actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("Self-replace error: {0}")]
    SelfReplace(String),
}

// updater.toml 全体の構造を表す設定ルート
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UpdaterConfig {
    // GitHubリポジトリやリリース取得に関する設定
    pub github: GitHubConfig,
    // エラー時の挙動やバックアップなどの動作設定
    pub behavior: BehaviorConfig,
    // ユーザー設定を保護しつつ1項目ずつ確認マージする対象ファイルのリスト
    pub protected_configs: Vec<ProtectedConfigTarget>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GitHubConfig {
    // GitHubリポジトリのオーナー名（ユーザー名またはOrganization名）
    pub owner: String,
    // GitHubリポジトリ名
    pub repo: String,
    // 現在のアプリバージョン（例: "0.1.0"）
    pub current_version: String,
    // プレリリース版も更新対象に含めるかどうか
    pub include_prerelease: bool,
    // プライベートリポジトリ用やAPIレート制限緩和用のGitHubトークン
    pub github_token: Option<String>,
    // ダウンロード対象バイナリを特定するためのファイル名パターン
    pub asset_name_pattern: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BehaviorConfig {
    // .sha256 チェックサムが存在しない/取得できない場合に処理を止めるか
    pub require_checksum: bool,
    // バイナリ置換前に現在の実行ファイルを .bak として退避するか
    pub backup_binary: bool,
    // エラーが発生してもアプリ全体を落とさず警告を出して継続するか
    pub continue_on_error: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProtectedConfigTarget {
    // ローカルにある保護対象の設定ファイルパス（例: "config.toml"）
    pub local_path: String,
    // GitHubリリースのアセットとして公開されている最新テンプレート名
    pub remote_asset_name: String,
}

/*
updater.toml が存在しない場合や読み込みに失敗した際に使うデフォルト設定を生成する関数
*/
impl Default for UpdaterConfig {
    fn default() -> Self {
        // 実行中のOSに合わせてデフォルトのバイナリアセット名を切り替える
        let default_asset = if cfg!(target_os = "windows") {
            "ImageConverter-windows-x86_64.exe".to_string()
        } else {
            "ImageConverter-linux-x86_64".to_string()
        };

        Self {
            github: GitHubConfig {
                owner: option_env!("IMAGE_CONVERTER_GITHUB_OWNER")
                    .unwrap_or("rado1049")
                    .to_string(),
                repo: option_env!("IMAGE_CONVERTER_GITHUB_REPO")
                    .unwrap_or("ImageConverter")
                    .to_string(),
                // ビルド時にCargoのバージョンがあれば取得し、なければ "0.1.0" にフォールバックする
                current_version: option_env!("CARGO_PKG_VERSION")
                    .unwrap_or("0.1.0")
                    .to_string(),
                include_prerelease: false,
                github_token: None,
                asset_name_pattern: default_asset,
            },
            behavior: BehaviorConfig {
                require_checksum: true,
                backup_binary: true,
                continue_on_error: true,
            },
            protected_configs: vec![ProtectedConfigTarget {
                local_path: "config.toml".to_string(),
                remote_asset_name: "config.default.toml".to_string(),
            }],
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
pub struct GitHubRelease {
    // リリースのタグ名（例: "v1.2.0"）
    pub tag_name: String,
    // リリースタイトル（未使用だがJSONデシリアライズ用に保持）
    #[allow(dead_code)]
    pub name: Option<String>,
    // リリースノート本文
    pub body: Option<String>,
    // プレリリースフラグ
    pub prerelease: bool,
    // 下書きフラグ（trueのものは公開前なので除外する）
    pub draft: bool,
    // リリースに紐づくダウンロードアセット一覧
    pub assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct GitHubAsset {
    // アセットのファイル名
    pub name: String,
    // アセットのダウンロードURL
    pub browser_download_url: String,
    // ファイルサイズ（バイト単位・未使用だがJSONデシリアライズ用に保持）
    #[allow(dead_code)]
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct ConfigDiffItem {
    // 設定ファイルの階層キーパス（例: "server.port"）
    pub key_path: String,
    // 現在の設定値（新規追加キーの場合は None）
    pub old_value: Option<String>,
    // リモートテンプレート側の新しい値
    pub new_value: String,
    // ローカルに存在しない新規追加項目かどうか
    pub is_new_key: bool,
}

pub struct Updater {
    // updater.toml のファイルパス
    config_path: PathBuf,
    // 読み込んだアップデーター設定
    pub config: UpdaterConfig,
    // GitHub APIおよびアセットダウンロード用のHTTPクライアント
    client: reqwest::Client,
}

impl Updater {
    pub fn config_path() -> PathBuf {
        let config_dir = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|path| path.parent().map(PathBuf::from))
            })
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let config_dir = config_dir.join("ImageConverter");
        let path = config_dir.join("updater.toml");

        if let Err(error) = fs::create_dir_all(&config_dir) {
            eprintln!(
                "[Warning] Failed to create config directory '{}': {}",
                config_dir.display(),
                error
            );
            return path;
        }

        if !path.exists() {
            let mut legacy_paths = Vec::new();
            if let Ok(executable) = std::env::current_exe()
                && let Some(executable_dir) = executable.parent()
            {
                legacy_paths.push(executable_dir.join("updater.toml"));
            }
            if let Ok(current_dir) = std::env::current_dir() {
                legacy_paths.push(current_dir.join("updater.toml"));
            }

            for legacy_path in legacy_paths {
                if legacy_path.is_file() {
                    if let Err(error) = fs::copy(&legacy_path, &path) {
                        eprintln!(
                            "[Warning] Failed to migrate '{}' to '{}': {}",
                            legacy_path.display(),
                            path.display(),
                            error
                        );
                    }
                    break;
                }
            }
        }

        path
    }

    /*
    UpdaterConfig の各項目に説明コメントを付与した TOML 文字列を構築する関数
    */
    fn render_annotated_toml(cfg: &UpdaterConfig) -> String {
        /*
        指定したテーブル内のキーの直前にコメントを付与するヘルパー関数
        */
        fn set_key_comment(table: &mut Table, key: &str, comment: &str) {
            // `=` の後ろではなくキー名の直前にコメントを設定して `key = value` の並びを保つ
            if let Some(mut key_mut) = table.key_mut(key) {
                key_mut.leaf_decor_mut().set_prefix(comment);
            }
        }

        let mut doc = DocumentMut::new();

        // [github] テーブルと各項目の説明コメントを組み立てる
        let mut github_tbl = Table::new();
        github_tbl
            .decor_mut()
            .set_prefix("# GitHub repository and release settings\n");

        github_tbl.insert("owner", value(&cfg.github.owner));
        set_key_comment(
            &mut github_tbl,
            "owner",
            "# GitHub repository owner (username or organization)\n",
        );

        github_tbl.insert("repo", value(&cfg.github.repo));
        set_key_comment(&mut github_tbl, "repo", "# GitHub repository name\n");

        github_tbl.insert("current_version", value(&cfg.github.current_version));
        set_key_comment(
            &mut github_tbl,
            "current_version",
            "# Current application version (e.g. \"0.1.0\")\n",
        );

        github_tbl.insert("include_prerelease", value(cfg.github.include_prerelease));
        set_key_comment(
            &mut github_tbl,
            "include_prerelease",
            "# Include pre-release versions when checking updates\n",
        );

        // トークンが設定されている場合のみ値を出力する
        if let Some(ref token) = cfg.github.github_token {
            github_tbl.insert("github_token", value(token));
            set_key_comment(
                &mut github_tbl,
                "github_token",
                "# Optional personal access token for private repos or higher API rate limits\n",
            );
        }

        github_tbl.insert("asset_name_pattern", value(&cfg.github.asset_name_pattern));
        set_key_comment(
            &mut github_tbl,
            "asset_name_pattern",
            "# Target binary asset filename pattern to download\n",
        );

        doc.insert("github", Item::Table(github_tbl));

        // [behavior] テーブルと各項目の説明コメントを組み立てる
        let mut behavior_tbl = Table::new();
        behavior_tbl
            .decor_mut()
            .set_prefix("\n# Updater runtime behavior settings\n");

        behavior_tbl.insert("require_checksum", value(cfg.behavior.require_checksum));
        set_key_comment(
            &mut behavior_tbl,
            "require_checksum",
            "# Require and verify a matching .sha256 checksum asset\n",
        );

        behavior_tbl.insert("backup_binary", value(cfg.behavior.backup_binary));
        set_key_comment(
            &mut behavior_tbl,
            "backup_binary",
            "# Create a .bak backup of the current binary before replacing it\n",
        );

        behavior_tbl.insert("continue_on_error", value(cfg.behavior.continue_on_error));
        set_key_comment(
            &mut behavior_tbl,
            "continue_on_error",
            "# Continue running without aborting on non-fatal or partial errors\n",
        );

        doc.insert("behavior", Item::Table(behavior_tbl));

        // [[protected_configs]] 配列テーブルと各要素の説明コメントを組み立てる
        let mut array_of_tables = ArrayOfTables::new();
        for target in &cfg.protected_configs {
            let mut entry = Table::new();
            entry.decor_mut().set_prefix(
                "\n# Protected configuration files merged item-by-item with user confirmation\n",
            );

            entry.insert("local_path", value(&target.local_path));
            set_key_comment(
                &mut entry,
                "local_path",
                "# Local path of the configuration file to protect\n",
            );

            entry.insert("remote_asset_name", value(&target.remote_asset_name));
            set_key_comment(
                &mut entry,
                "remote_asset_name",
                "# Asset filename of the latest default template in GitHub Releases\n",
            );

            array_of_tables.push(entry);
        }

        doc.insert("protected_configs", Item::ArrayOfTables(array_of_tables));

        // 先頭の余分な改行を整えて返す
        doc.to_string().trim_start().to_string()
    }

    /*
    設定ファイルを読み込む関数。存在しない場合は説明コメント付きの初期TOMLを生成し、
    読み込みやパースに失敗した場合もデフォルト設定で安全に起動を継続する。
    */
    pub fn load_or_init<P: AsRef<Path>>(config_path: P) -> Self {
        // 渡されたパスを PathBuf に変換する
        let path = config_path.as_ref().to_path_buf();

        // 設定ファイルが存在すれば読み込み、なければ説明付きで新規作成する
        let config = if path.exists() {
            match fs::read_to_string(&path) {
                Ok(content) => match toml::from_str::<UpdaterConfig>(&content) {
                    Ok(cfg) => cfg,
                    Err(e) => {
                        eprintln!(
                            "[Warning] Invalid TOML in '{}', using default config: {}",
                            path.display(),
                            e
                        );
                        UpdaterConfig::default()
                    }
                },
                Err(e) => {
                    eprintln!(
                        "[Warning] Failed to read '{}', using default config: {}",
                        path.display(),
                        e
                    );
                    UpdaterConfig::default()
                }
            }
        } else {
            // 新規生成用のデフォルト設定と説明コメント付きTOMLを用意する
            let default_cfg = UpdaterConfig::default();
            let toml_str = Self::render_annotated_toml(&default_cfg);
            // 親ディレクトリが指定されている場合は先に作成する
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = fs::write(&path, toml_str) {
                eprintln!(
                    "[Warning] Failed to create initial config '{}': {}",
                    path.display(),
                    e
                );
            }
            default_cfg
        };
        let mut config = config;
        let build_defaults = UpdaterConfig::default();
        let mut migrated_placeholders = false;
        if config.github.owner == "your-username" {
            config.github.owner = build_defaults.github.owner;
            migrated_placeholders = true;
        }
        if config.github.repo == "your-repo" {
            config.github.repo = build_defaults.github.repo;
            migrated_placeholders = true;
        }
        if config.github.asset_name_pattern == "app-windows-x86_64.exe" {
            config.github.asset_name_pattern = build_defaults.github.asset_name_pattern;
            migrated_placeholders = true;
        }
        config.github.current_version = build_defaults.github.current_version;
        if migrated_placeholders {
            let toml_str = Self::render_annotated_toml(&config);
            if let Err(error) = fs::write(&path, toml_str) {
                eprintln!(
                    "[Warning] Failed to update placeholder values in '{}': {}",
                    path.display(),
                    error
                );
            }
        }

        // GitHub API 要求に必要な共通HTTPヘッダーを構築する
        let mut headers = HeaderMap::new();
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static("Rust-Safe-Updater/1.0"),
        );
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );

        // トークンが設定されている場合は Bearer 認証ヘッダーを追加する
        if let Some(ref token) = config.github.github_token {
            // 前後の空白や改行を取り除いて空文字チェックを行う
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                let auth_val = format!("Bearer {}", trimmed);
                if let Ok(header_val) = HeaderValue::from_str(&auth_val) {
                    headers.insert(AUTHORIZATION, header_val);
                }
            }
        }

        // HTTPクライアントを初期化し、失敗時は標準クライアントにフォールバックする
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap_or_else(|e| {
                eprintln!(
                    "[Warning] Failed to build HTTP client, falling back to default client: {}",
                    e
                );
                reqwest::Client::new()
            });

        Self {
            config_path: path,
            config,
            client,
        }
    }

    /*
    現在のアップデーター設定（更新後の current_version など）を説明コメント付きでTOMLファイルへ保存する関数
    */
    pub fn save_config(&self) {
        let toml_str = Self::render_annotated_toml(&self.config);
        if let Err(e) = fs::write(&self.config_path, toml_str) {
            eprintln!(
                "[Warning] Failed to save '{}': {}",
                self.config_path.display(),
                e
            );
        }
    }

    /*
    GitHub Releases API からリリース一覧を取得し、現在のバージョンより新しいリリースがあれば返す関数
    */
    pub async fn check_for_update(&self) -> Result<Option<GitHubRelease>, UpdaterError> {
        // 初期プレースホルダーのままの場合は通信せずにスキップする
        if self.config.github.owner.trim().is_empty()
            || self.config.github.repo.trim().is_empty()
            || (self.config.github.owner == "your-username"
                && self.config.github.repo == "your-repo")
        {
            eprintln!(
                "[Warning] github.owner / github.repo in updater.toml is not configured. Skipping update check."
            );
            return Ok(None);
        }

        // 対象リポジトリの Releases エンドポイントURLを組み立てる
        let url = format!(
            "https://api.github.com/repos/{}/{}/releases",
            self.config.github.owner.trim(),
            self.config.github.repo.trim()
        );

        // APIからリリース一覧を取得してデシリアライズする
        let releases: Vec<GitHubRelease> = match self.client.get(&url).send().await {
            Ok(resp) => match resp.error_for_status() {
                Ok(ok_resp) => match ok_resp.json().await {
                    Ok(list) => list,
                    Err(e) => {
                        if self.config.behavior.continue_on_error {
                            eprintln!("[Warning] Failed to parse GitHub response: {}", e);
                            return Ok(None);
                        }
                        return Err(UpdaterError::Http(e));
                    }
                },
                Err(e) => {
                    if self.config.behavior.continue_on_error {
                        eprintln!(
                            "[Warning] GitHub API status error ({}). Skipping update check.",
                            e
                        );
                        return Ok(None);
                    }
                    return Err(UpdaterError::Http(e));
                }
            },
            Err(e) => {
                if self.config.behavior.continue_on_error {
                    eprintln!(
                        "[Warning] Network error while contacting GitHub: {}. Skipping update check.",
                        e
                    );
                    return Ok(None);
                }
                return Err(UpdaterError::Http(e));
            }
        };

        // 先頭の 'v' を除いてセマンティックバージョンとして解析する
        let current_ver =
            match Version::parse(self.config.github.current_version.trim_start_matches('v')) {
                Ok(v) => v,
                Err(e) => {
                    if self.config.behavior.continue_on_error {
                        eprintln!("[Warning] Failed to parse current_version: {}", e);
                        return Ok(None);
                    }
                    return Err(UpdaterError::Semver(e));
                }
            };

        // 条件を満たす最初の新しいリリースを返す
        for release in releases {
            if release.draft {
                continue;
            }
            if release.prerelease && !self.config.github.include_prerelease {
                continue;
            }

            // タグ名の 'v' 接頭辞を除去してバージョン比較を行う
            let tag_clean = release.tag_name.trim_start_matches('v');
            if let Ok(remote_ver) = Version::parse(tag_clean)
                && remote_ver > current_ver
            {
                return Ok(Some(release));
            }
        }

        Ok(None)
    }

    /*
    対象バイナリのダウンロード・SHA-256検証・保護設定ファイルの1項目ずつ確認マージ・
    実行バイナリの安全な置換を一連で実行する関数
    */
    pub async fn apply_update<F>(
        &mut self,
        release: &GitHubRelease,
        mut confirm_callback: F,
    ) -> Result<bool, UpdaterError>
    where
        F: FnMut(&str, &ConfigDiffItem) -> bool,
    {
        // リリースアセットから現在の環境向けバイナリを探す
        let target_asset = match release
            .assets
            .iter()
            .find(|a| a.name.contains(&self.config.github.asset_name_pattern))
        {
            Some(asset) => asset,
            None => {
                let err =
                    UpdaterError::AssetNotFound(self.config.github.asset_name_pattern.clone());
                if self.config.behavior.continue_on_error {
                    eprintln!("[Warning] {}. Skipping update.", err);
                    return Ok(false);
                }
                return Err(err);
            }
        };

        // バイナリデータをメモリにダウンロードする
        let binary_bytes = match self
            .client
            .get(&target_asset.browser_download_url)
            .send()
            .await
        {
            Ok(resp) => match resp.error_for_status() {
                Ok(ok_resp) => match ok_resp.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        if self.config.behavior.continue_on_error {
                            eprintln!("[Warning] Failed while receiving binary stream: {}", e);
                            return Ok(false);
                        }
                        return Err(UpdaterError::Http(e));
                    }
                },
                Err(e) => {
                    if self.config.behavior.continue_on_error {
                        eprintln!("[Warning] Failed to download binary asset: {}", e);
                        return Ok(false);
                    }
                    return Err(UpdaterError::Http(e));
                }
            },
            Err(e) => {
                if self.config.behavior.continue_on_error {
                    eprintln!("[Warning] Network error while downloading binary: {}", e);
                    return Ok(false);
                }
                return Err(UpdaterError::Http(e));
            }
        };

        // 対応する .sha256 アセット名を生成してハッシュ検証を行う
        let checksum_asset_name = format!("{}.sha256", target_asset.name);
        if let Some(sha_asset) = release
            .assets
            .iter()
            .find(|a| a.name == checksum_asset_name)
        {
            let checksum_result = self
                .client
                .get(&sha_asset.browser_download_url)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            let checksum_text = match checksum_result {
                Ok(response) => match response.text().await {
                    Ok(text) => Some(text),
                    Err(error) if self.config.behavior.require_checksum => {
                        if self.config.behavior.continue_on_error {
                            eprintln!(
                                "[Warning] Failed to read checksum, skipping update: {error}"
                            );
                            return Ok(false);
                        }
                        return Err(UpdaterError::Http(error));
                    }
                    Err(error) => {
                        eprintln!("[Warning] Failed to read checksum, continuing anyway: {error}");
                        None
                    }
                },
                Err(error) => {
                    if self.config.behavior.require_checksum {
                        if self.config.behavior.continue_on_error {
                            eprintln!(
                                "[Warning] Failed to fetch checksum, skipping update: {error}"
                            );
                            return Ok(false);
                        }
                        return Err(UpdaterError::Http(error));
                    } else {
                        eprintln!(
                            "[Warning] Failed to fetch checksum, continuing anyway: {}",
                            error
                        );
                        None
                    }
                }
            };
            if let Some(expected_raw) = checksum_text {
                // "<hash>  <filename>" 形式の先頭トークンから期待ハッシュを抽出する
                let expected_hash = expected_raw
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_lowercase();

                // ダウンロードしたバイナリのSHA-256ハッシュを計算する
                let mut hasher = Sha256::new();
                hasher.update(&binary_bytes);
                let actual_hash = hex::encode(hasher.finalize());

                if expected_hash.len() != 64
                    || !expected_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                    || expected_hash != actual_hash
                {
                    let err = UpdaterError::ChecksumMismatch {
                        expected: expected_hash,
                        actual: actual_hash,
                    };
                    if self.config.behavior.continue_on_error {
                        eprintln!("[Warning] {}. Aborting update for safety.", err);
                        return Ok(false);
                    }
                    return Err(err);
                }
            }
        } else if self.config.behavior.require_checksum {
            let err = UpdaterError::AssetNotFound(checksum_asset_name);
            if self.config.behavior.continue_on_error {
                eprintln!("[Warning] {}. Skipping update.", err);
                return Ok(false);
            }
            return Err(err);
        } else {
            eprintln!(
                "[Warning] {} not found, skipping checksum check because require_checksum=false.",
                checksum_asset_name
            );
        }

        // 借用競合を避けるため保護設定リストをクローンして順次マージする
        let protected_targets = self.config.protected_configs.clone();
        for target in protected_targets {
            if let Some(remote_cfg_asset) = release
                .assets
                .iter()
                .find(|a| a.name == target.remote_asset_name)
            {
                match self
                    .client
                    .get(&remote_cfg_asset.browser_download_url)
                    .send()
                    .await
                {
                    Ok(resp) => match resp.error_for_status() {
                        Ok(ok_resp) => match ok_resp.text().await {
                            Ok(remote_toml_text) => {
                                if let Err(e) = self.merge_toml_carefully(
                                    &target.local_path,
                                    &remote_toml_text,
                                    &mut confirm_callback,
                                ) {
                                    eprintln!(
                                        "[Warning] Error while merging '{}', skipping file: {}",
                                        target.local_path, e
                                    );
                                }
                            }
                            Err(e) => {
                                eprintln!(
                                    "[Warning] Failed to read remote config '{}': {}",
                                    target.remote_asset_name, e
                                );
                            }
                        },
                        Err(e) => {
                            eprintln!(
                                "[Warning] Failed to download remote config '{}': {}",
                                target.remote_asset_name, e
                            );
                        }
                    },
                    Err(e) => {
                        eprintln!(
                            "[Warning] Network error while fetching remote config '{}': {}",
                            target.remote_asset_name, e
                        );
                    }
                }
            }
        }

        // OSの一時ディレクトリにダウンロードしたバイナリを一時保存する
        let temp_dir = std::env::temp_dir();
        let mut temp_bin_path = None;
        for _ in 0..10 {
            let sequence = UPDATE_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let candidate = temp_dir.join(format!(
                "image-converter-update-{}-{sequence}.tmp",
                std::process::id()
            ));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(&binary_bytes) {
                        let _ = fs::remove_file(&candidate);
                        if self.config.behavior.continue_on_error {
                            eprintln!("[Warning] Failed to write temporary binary: {error}");
                            return Ok(false);
                        }
                        return Err(UpdaterError::Io(error));
                    }
                    temp_bin_path = Some(candidate);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    if self.config.behavior.continue_on_error {
                        eprintln!("[Warning] Failed to create temporary binary: {error}");
                        return Ok(false);
                    }
                    return Err(UpdaterError::Io(error));
                }
            }
        }
        let Some(temp_bin_path) = temp_bin_path else {
            let error = io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not allocate a unique temporary update file",
            );
            if self.config.behavior.continue_on_error {
                eprintln!("[Warning] Failed to create temporary binary: {error}");
                return Ok(false);
            }
            return Err(UpdaterError::Io(error));
        };

        // Linux / macOS などのUnix系環境では実行権限（0755）を付与する
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&temp_bin_path) {
                let mut perms = meta.permissions();
                perms.set_mode(0o755);
                let _ = fs::set_permissions(&temp_bin_path, perms);
            }
        }

        // 設定が有効な場合、置換前に現在の実行ファイルを .bak としてバックアップする
        if self.config.behavior.backup_binary {
            let backup_result = std::env::current_exe().and_then(|current_exe| {
                let mut backup_path = current_exe.clone();
                backup_path.set_extension("bak");
                fs::copy(current_exe, backup_path).map(|_| ())
            });
            if let Err(error) = backup_result {
                let _ = fs::remove_file(&temp_bin_path);
                if self.config.behavior.continue_on_error {
                    eprintln!("[Warning] Failed to back up current binary: {error}");
                    return Ok(false);
                }
                return Err(UpdaterError::Io(error));
            }
        }

        // 実行中のバイナリを安全に差し替える
        if let Err(e) = self_replace::self_replace(&temp_bin_path) {
            let _ = fs::remove_file(&temp_bin_path);
            let err = UpdaterError::SelfReplace(e.to_string());
            if self.config.behavior.continue_on_error {
                eprintln!("[Warning] {}. Keeping current binary.", err);
                return Ok(false);
            }
            return Err(err);
        }

        // 置換が終わったら一時ファイルを削除する
        let _ = fs::remove_file(&temp_bin_path);

        // updater.toml の現在バージョンを新しいタグのバージョンへ更新して保存する
        self.config.github.current_version = release.tag_name.trim_start_matches('v').to_string();
        self.save_config();

        Ok(true)
    }

    /*
    ローカルのTOML設定ファイルとリモートの最新TOMLテンプレートを比較し、
    コメントや書式を維持したまま1項目ずつ確認しながらマージする関数
    */
    fn merge_toml_carefully<F>(
        &self,
        local_path: &str,
        remote_toml_str: &str,
        confirm_callback: &mut F,
    ) -> Result<(), UpdaterError>
    where
        F: FnMut(&str, &ConfigDiffItem) -> bool,
    {
        let local_p = Path::new(local_path);
        // ローカルに設定ファイルが存在しない場合はリモートテンプレートをそのまま配置する
        if !local_p.exists() {
            if let Some(parent) = local_p.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)?;
            }
            fs::write(local_p, remote_toml_str)?;
            return Ok(());
        }

        // コメントや空白を保持したまま編集できるよう toml_edit の DocumentMut で読み込む
        let local_str = fs::read_to_string(local_p)?;
        let mut local_doc = local_str.parse::<DocumentMut>()?;
        let remote_doc = remote_toml_str.parse::<DocumentMut>()?;

        // 万が一に備えて変更前の設定ファイルを .bak として保存する
        let backup_path = format!("{}.bak", local_path);
        let _ = fs::write(&backup_path, &local_str);

        // 1項目でも変更が適用されたかを記録するフラグ
        let mut modified = false;
        self.diff_and_merge_table(
            local_path,
            "",
            local_doc.as_table_mut(),
            remote_doc.as_table(),
            confirm_callback,
            &mut modified,
        );

        // 変更があった場合のみファイルを書き換える
        if modified {
            fs::write(local_p, local_doc.to_string())?;
        }

        Ok(())
    }

    /*
    TOMLテーブルを再帰的に走査し、新規追加項目や値が異なる項目を
    1つずつコールバックで確認してから反映する関数
    */
    fn diff_and_merge_table<F>(
        &self,
        file_name: &str,
        prefix: &str,
        local_table: &mut Table,
        remote_table: &Table,
        confirm_callback: &mut F,
        modified: &mut bool,
    ) where
        F: FnMut(&str, &ConfigDiffItem) -> bool,
    {
        for (key, remote_item) in remote_table.iter() {
            // ネストされたセクション名をドット区切りのキーパスとして組み立てる
            let full_key = if prefix.is_empty() {
                key.to_string()
            } else {
                format!("{}.{}", prefix, key)
            };

            match local_table.get_mut(key) {
                None => {
                    // ローカルに存在しない新しい設定キー
                    let diff = ConfigDiffItem {
                        key_path: full_key,
                        old_value: None,
                        new_value: remote_item.to_string().trim().to_string(),
                        is_new_key: true,
                    };

                    if confirm_callback(file_name, &diff) {
                        local_table.insert(key, remote_item.clone());
                        *modified = true;
                    }
                }
                Some(local_item) => {
                    // 両方ともサブテーブルならさらに深い階層へ再帰する
                    if let (Some(l_sub), Some(r_sub)) =
                        (local_item.as_table_mut(), remote_item.as_table())
                    {
                        self.diff_and_merge_table(
                            file_name,
                            &full_key,
                            l_sub,
                            r_sub,
                            confirm_callback,
                            modified,
                        );
                    } else if local_item.to_string().trim() != remote_item.to_string().trim() {
                        // 既存の値と異なる場合（ユーザーの独自設定を上書きする可能性があるため確認する）
                        let diff = ConfigDiffItem {
                            key_path: full_key,
                            old_value: Some(local_item.to_string().trim().to_string()),
                            new_value: remote_item.to_string().trim().to_string(),
                            is_new_key: false,
                        };

                        if confirm_callback(file_name, &diff) {
                            *local_item = remote_item.clone();
                            *modified = true;
                        }
                    }
                }
            }
        }
    }
}

/*
CLI上で設定項目の追加・変更を1件ずつ表示し、ユーザーに適用可否を入力させる関数
*/
pub fn cli_confirm_prompt(file_name: &str, diff: &ConfigDiffItem) -> bool {
    println!("\n--------------------------------------------------");
    println!("[Config Change Confirmation] File: {}", file_name);
    println!("Key          : {}", diff.key_path);
    if diff.is_new_key {
        println!("Change Type  : New key addition");
        println!("New Value    : {}", diff.new_value);
    } else {
        println!("Change Type  : Existing value change (custom override risk)");
        println!(
            "Current Value: {}",
            diff.old_value.as_deref().unwrap_or("none")
        );
        println!("New Value    : {}", diff.new_value);
    }
    print!("Apply this change? [y/N]: ");
    // 改行なしで出力したプロンプトを即座にコンソールへ反映させる
    let _ = io::stdout().flush();

    // 標準入力からユーザーの応答行を読み取る
    let mut input = String::new();
    match io::stdin().read_line(&mut input) {
        Ok(_) => matches!(input.trim().to_lowercase().as_str(), "y" | "yes"),
        Err(e) => {
            eprintln!("[Warning] Failed to read input, skipping change: {}", e);
            false
        }
    }
}
