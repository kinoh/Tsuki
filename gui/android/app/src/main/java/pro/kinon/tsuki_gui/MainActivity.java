package pro.kinon.tsuki_gui;

import android.app.Activity;
import android.app.AlertDialog;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.view.WindowInsets;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

public final class MainActivity extends Activity {
    private static final String CHAT = BuildConfig.SERVER + "/gui";
    private WebView web;

    private boolean allowed(Uri url) {
        String origin = url.getScheme() + "://" + url.getEncodedAuthority();
        return origin.equals(BuildConfig.SERVER) ||
            (BuildConfig.SERVER.startsWith("https:") && origin.equals("https://AUTH_HOST"));
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        FrameLayout frame = new FrameLayout(this);
        if (BuildConfig.DEBUG) WebView.setWebContentsDebuggingEnabled(true);
        web = new WebView(this);
        frame.addView(web);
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
                new AlertDialog.Builder(MainActivity.this).setMessage("接続できなかった")
                    .setPositiveButton("再接続", (dialog, which) -> web.loadUrl(CHAT))
                    .setNegativeButton("閉じる", (dialog, which) -> finish()).show();
            }
        });
        web.loadUrl(CHAT);
    }

    @Override protected void onDestroy() {
        ((FrameLayout) web.getParent()).removeView(web);
        web.destroy();
        super.onDestroy();
    }
}
