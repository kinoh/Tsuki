package pro.kinon.tsuki_gui;

import android.app.Activity;
import android.app.AlertDialog;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.WindowInsets;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

public final class MainActivity extends Activity {
    private static final String CHAT = BuildConfig.SERVER + "/gui";
    private static final String LOGIN = "https://AUTH_HOST/";
    private FrameLayout frame;
    private WebView web;
    private AlertDialog retryDialog;

    private boolean allowed(Uri url) {
        String origin = url.getScheme() + "://" + url.getEncodedAuthority();
        return origin.equals(BuildConfig.SERVER) ||
            (BuildConfig.SERVER.startsWith("https:") && origin.equals("https://AUTH_HOST"));
    }

    private static boolean isServerUrl(Uri url) {
        return (url.getScheme() + "://" + url.getEncodedAuthority()).equals(BuildConfig.SERVER);
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        frame = new FrameLayout(this);
        if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true);
        setContentView(frame);
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            frame.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets margin = insets.getInsets(WindowInsets.Type.systemBars()
                    | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                view.setPadding(margin.left, margin.top, margin.right, margin.bottom);
                return insets;
            });
            frame.requestApplyInsets();
        }
        openChat();
    }

    private void openChat() {
        web = new WebView(this);
        frame.addView(web);
        WebSettings settings = web.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return !allowed(request.getUrl());
            }
            @Override public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                if (!request.isForMainFrame() || isFinishing()) return;
                Log.w("Tsuki", "Navigation failed: " + error.getErrorCode());
                offerReconnect();
            }
            @Override public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse response) {
                if (!request.isForMainFrame() || isFinishing() || isDestroyed()) return;
                if (response.getStatusCode() != 401 || !BuildConfig.SERVER.startsWith("https:")) return;
                if (!isServerUrl(request.getUrl())) return;
                Log.i("Tsuki", "Authentication required, opening the login portal");
                view.post(() -> {
                    if (view == web && !isFinishing() && !isDestroyed()) {
                        view.loadUrl(LOGIN + "?rd=" + Uri.encode(CHAT) + "&rm=GET");
                    }
                });
            }
            @Override public boolean onRenderProcessGone(WebView view, RenderProcessGoneDetail detail) {
                Log.w("Tsuki", "WebView renderer stopped, crashed=" + detail.didCrash());
                discard(view);
                offerReconnect();
                return true;
            }
        });
        web.loadUrl(CHAT);
    }

    private void offerReconnect() {
        if (isFinishing() || isDestroyed() || retryDialog != null) return;
        retryDialog = new AlertDialog.Builder(this).setMessage("接続できなかった")
            .setPositiveButton("再接続", (dialog, which) -> {
                if (web == null) openChat();
                else web.loadUrl(CHAT);
            })
            .setNegativeButton("閉じる", (dialog, which) -> finish())
            .setCancelable(false)
            .create();
        retryDialog.setOnDismissListener(dialog -> retryDialog = null);
        retryDialog.show();
    }

    private void discard(WebView view) {
        if (view == web) web = null;
        frame.removeView(view);
        view.destroy();
    }

    @Override protected void onDestroy() {
        if (retryDialog != null) retryDialog.dismiss();
        if (web != null) discard(web);
        super.onDestroy();
    }
}
