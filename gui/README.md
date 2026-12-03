# Tsuki の会話アプリ

デスクトップと Android は、サーバーの `/gui` で同じアバターと会話を表示する。入力、会話履歴、発話の差分は同一の WebSocket `/ws` で送受信する。「設定・状態」から自発行動の切り替えや開発用の時計を開ける。

## デスクトップ

ルートで `task dev` を起動し、別のターミナルで以下を実行する。

```sh
cd gui/desktop
npm ci
npm run dev
```

Electron の小窓は最前面に表示される。アバターか見出しをドラッグして移動できる。Enter で送信、Shift+Enter で改行する。

配布用には `npm run package` を実行する。Windows と Linux の x64 版をまとめて作るコマンドは `npm run package -- --platform=linux,win32 --arch=x64`。出力は `gui/desktop/dist/`。配布版は `https://TSUKI_HOST/gui` を開く。ローカルで使う場合は実行ファイルに `--local-port=4310` を渡す。

## Android

JDK 17、Android SDK Platform 36、Build Tools 36.0.0 を用意し、`ANDROID_HOME` を設定する。USB 接続の端末やエミュレーターでローカルサーバーに接続するには、ルートで `task dev` を起動してから以下を実行する。

```sh
cd gui/android
./gradlew :app:installLocalDebug
adb reverse tcp:4310 tcp:4310
adb shell am start -n pro.kinon.tsuki_gui.local.debug/pro.kinon.tsuki_gui.MainActivity
```

サーバーのポートを変えた場合は `adb reverse` の右側にそのポートを指定する。本番接続用の APK は `:app:assembleProductionDebug` でビルドし、`app/build/outputs/apk/production/debug/` からインストールする。未ログインで `/gui` が 401 を返すと、アプリ自身が conoha-admin の認証画面を開き、ログイン後に会話へ戻る。デバッグ署名のビルドは旧アプリと別のアプリ ID を使う。

GitHub Actions の「Build conversation apps」は、`main` の `gui/**` またはワークフロー自体の更新で自動実行される。手動実行もできる。Windows・Linux x64 のアーカイブと署名済みの本番 APK をビルドし、既存の GitHub Secrets（`SSH_PRIVATE_KEY`、`SERVER_HOST`、`SERVER_USER`）で自前サーバーの `/var/tsuki/upload/` へ `scp` で転送する。ファイル名は `<コミットSHA>.zip`（Windows）、`<コミットSHA>.tar.gz`（Linux）、`<コミットSHA>.apk`（Android）。GitHub Actions の Artifacts は使わない。

Android のリリース署名には既存の GitHub Secrets（`ANDROID_KEY_BASE64`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`）を使う。SSH 接続・署名に必要な Secret が未設定ならジョブは失敗する。
