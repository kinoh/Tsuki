# Tsuki の会話アプリ

## デスクトップ

Rust の stable ツールチェーンと [Tauri 2 の OS 別ビルド環境](https://v2.tauri.app/start/prerequisites/)を用意する。ルートで `task dev` を起動し、別のターミナルで以下を実行する。

```sh
cd gui/app
npm ci
npm run dev
```

Windows では `npm run package -- --bundles msi`、Linux では `npm run package -- --bundles appimage` で配布用にビルドする。成果物は `src-tauri/target/release/bundle/` に生成される。配布版をローカルサーバーにつなぐ場合は、実行ファイルに `--local-port=4310` を渡す。

## Android

JDK、Android SDK、NDK と端末に対応する Rust の Android ターゲットを用意し、`JAVA_HOME`、`ANDROID_HOME`、`NDK_HOME` を設定する。必要なバージョンは [ビルドワークフロー](../.github/workflows/gui.yml)を参照する。

USB 接続の端末やエミュレーターでは、ルートで `task dev` を起動してから以下を実行する。

```sh
cd gui/app
npm ci
adb reverse tcp:4310 tcp:4310
npm run tauri -- android dev
```

配布用 APK は `npm run tauri -- android build --apk true --aab false` でビルドする。

サーバーのポートを変えた場合は `adb reverse` の右側にそのポートを指定する。
