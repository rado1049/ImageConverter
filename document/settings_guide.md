# アプリ設定ファイル

設定ファイルは初回起動時に自動作成されます。Windowsでは通常、次の場所です。

```text
%APPDATA%\ImageConverter\settings.toml
```

起動時に選択した変換形式、出力先、ファイル名テンプレート、JPEG品質、PNG圧縮レベル、GIF色数、ICOサイズを読み込みます。各設定を変更するとすぐに保存されるため、次回起動時も前回の値が使われます。選択した入力ファイルと変換ログは保存しません。

## 設定例

```toml
format = "png"
output_dir = ""
custom_output_dir = false
name_template = "{name}"
jpeg_quality = 90
png_compression = 6
gif_colors = 256
ico_sizes = [16, 32, 48, 64, 128, 256]
```

- `format`: `jpg` / `png` / `gif` / `ico` / `webp`
- `output_dir`: `custom_output_dir = true` の場合に使う出力先絶対パス
- `custom_output_dir`: `false` なら入力画像ごとの元フォルダへ保存
- `name_template`: `{name}` は元ファイル名に置換。複数ファイルでは、固定名に連番を追加
- `jpeg_quality`: 1〜100
- `png_compression`: 0〜9
- `gif_colors`: 16 / 32 / 64 / 128 / 256
- `ico_sizes`: 1〜256のICOサイズ一覧

サンプルはリポジトリの `settings.example.toml` にあります。設定ファイルが壊れている場合は初期値で起動し、ログに読み込みエラーを表示します。

## 更新設定ファイル

GitHubの更新先などを設定する `updater.toml` も、実行ファイルの外に作成されます。

```text
%APPDATA%\ImageConverter\updater.toml
```

以前のバージョンで実行ファイルと同じフォルダに `updater.toml` がある場合、初回起動時に上記の場所へコピーします。GitHubの `owner` と `repo` を編集する場合は、この外部ファイルを変更してください。
