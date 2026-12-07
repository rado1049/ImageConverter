# GitHub Release と自動更新

このアプリは GitHub Releases を起動時に確認し、新しいバージョンがあれば更新ダイアログを表示します。`updater.toml` の `owner` / `repo` が初期値のままでも、GitHub Actions でビルドしたバイナリにはリポジトリ情報が埋め込まれます。開発用のローカルビルドでは `IMAGE_CONVERTER_GITHUB_OWNER` と `IMAGE_CONVERTER_GITHUB_REPO` を設定するか、`updater.toml` を編集してください。

## リリース手順

1. `Cargo.toml` の `version` を新しい SemVer に更新します。
2. その値と一致する `v` 付きタグを push します（例: `v0.2.0`）。
3. `.github/workflows/release.yml` が Windows 用バイナリと SHA-256 ファイルをビルドし、GitHub Release に添付します。

更新アセット名は `ImageConverter-windows-x86_64.exe` と、そのファイル名に `.sha256` を付けたチェックサムファイルです。チェックサム検証は標準で必須です。更新後は新しい実行ファイルに置き換わり、`updater.toml` のバージョンも保存されます。

バージョン番号は `Cargo.toml` が基準です。タグと一致しない場合、誤った更新が配信されないようリリースジョブは失敗します。
