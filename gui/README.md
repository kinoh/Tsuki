# Tsuki の会話アプリ

## デスクトップ

ルートで `task dev` を起動し、別のターミナルで以下を実行する。

```sh
cd gui/desktop
npm ci
npm run dev
```

配布用のビルドは `npm run package -- --platform=linux,win32 --arch=x64`。配布版をローカルサーバーにつなぐ場合は、実行ファイルに `--local-port=4310` を渡す。

## Android

JDK と Android SDK を用意し、`ANDROID_HOME` を設定する。必要なバージョンは [ビルドワークフロー](../.github/workflows/gui.yml)を参照する。

USB 接続の端末やエミュレーターでは、ルートで `task dev` を起動してから以下を実行する。

```sh
cd gui/android
./gradlew :app:installLocalDebug
adb reverse tcp:4310 tcp:4310
adb shell am start -n pro.kinon.tsuki_gui.local.debug/pro.kinon.tsuki_gui.MainActivity
```

サーバーのポートを変えた場合は `adb reverse` の右側にそのポートを指定する。
