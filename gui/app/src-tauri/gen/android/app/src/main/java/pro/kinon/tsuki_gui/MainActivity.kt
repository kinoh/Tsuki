package pro.kinon.tsuki_gui

import android.Manifest
import android.app.AlertDialog
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.util.Log
import android.view.ViewGroup
import android.webkit.*
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import org.json.JSONObject

class MainActivity : TauriActivity() {
    private val server = if (BuildConfig.DEBUG) "http://127.0.0.1:4310" else "https://TSUKI_HOST"
    private val chat = "$server/gui"
    private var retry: AlertDialog? = null

    /** FCM の登録トークン。会話画面が接続のたびに読み、サーバーへ登録する */
    @Volatile private var pushToken = ""
    private var webView: WebView? = null

    /** 会話画面から呼べる窓口。登録トークンを渡すだけで、ほかの操作は受け付けない */
    private val native = object {
        @JavascriptInterface
        fun pushToken(): String = this@MainActivity.pushToken
    }

    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        Log.i("Tsuki", "Notification permission ${if (granted) "granted" else "denied"}")
        if (granted) fetchPushToken()
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        this.webView = webView
        webView.settings.allowFileAccess = false
        webView.settings.allowContentAccess = false
        webView.addJavascriptInterface(native, "TsukiNative")
        preparePush()
        ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
            val padding = insets.getInsets(WindowInsetsCompat.Type.systemBars() or
                WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime())
            view.setPadding(padding.left, padding.top, padding.right, padding.bottom)
            insets
        }
    }

    fun chatClient(wry: WebViewClient): WebViewClient = object : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
            wry.shouldInterceptRequest(view, request)

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
            wry.shouldOverrideUrlLoading(view, request)

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) =
            wry.onPageStarted(view, url, favicon)

        override fun onPageFinished(view: WebView, url: String) = wry.onPageFinished(view, url)

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (!request.isForMainFrame || BuildConfig.DEBUG || response.statusCode != 401) return
            if ("${request.url.scheme}://${request.url.encodedAuthority}" != server) return
            Log.i("Tsuki", "Authentication required, opening the login portal")
            view.post {
                if (view.isAttachedToWindow && !isFinishing && !isDestroyed)
                    view.loadUrl("https://AUTH_HOST/?rd=${Uri.encode(chat)}&rm=GET")
            }
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame) return
            Log.w("Tsuki", "Navigation failed: ${error.errorCode} ${error.description}")
            offerReconnect { view.loadUrl(chat) }
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            Log.w("Tsuki", "WebView renderer stopped, crashed=${detail.didCrash()}")
            retry?.dismiss()
            retry = null
            (view.parent as? ViewGroup)?.removeView(view)
            if (webView === view) webView = null
            view.destroy()
            offerReconnect { recreate() }
            return true
        }
    }

    /** 通知の許可を確かめてからトークンを取る。許可が無ければ通知は登録しない */
    private fun preparePush() {
        if (FirebaseApp.getApps(this).isEmpty()) {
            val settings = listOf(BuildConfig.FCM_APPLICATION_ID, BuildConfig.FCM_PROJECT_ID, BuildConfig.FCM_API_KEY)
            if (settings.any { it.isEmpty() }) {
                Log.w("Tsuki", "Push notifications are disabled: this build has no Firebase settings")
                return
            }
            FirebaseApp.initializeApp(this, FirebaseOptions.Builder()
                .setApplicationId(BuildConfig.FCM_APPLICATION_ID)
                .setProjectId(BuildConfig.FCM_PROJECT_ID)
                .setApiKey(BuildConfig.FCM_API_KEY)
                .build())
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
            return
        }
        fetchPushToken()
    }

    private fun fetchPushToken() {
        FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
            if (!task.isSuccessful) {
                Log.e("Tsuki", "Could not get the push token", task.exception)
                return@addOnCompleteListener
            }
            pushToken = task.result
            Log.i("Tsuki", "Push token is ready")
            val detail = JSONObject.quote(pushToken)
            webView?.post {
                webView?.evaluateJavascript("window.dispatchEvent(new CustomEvent('tsuki-push-token', { detail: $detail }))", null)
            }
        }
    }

    private fun offerReconnect(connect: () -> Unit) {
        if (retry != null || isFinishing || isDestroyed) return
        retry = AlertDialog.Builder(this).setMessage("接続できなかった")
            .setPositiveButton("再接続") { _, _ -> connect() }
            .setNegativeButton("閉じる") { _, _ -> finish() }
            .setCancelable(false).create().also {
                it.setOnDismissListener { _ -> if (retry === it) retry = null }
                it.show()
            }
    }

    override fun onDestroy() {
        retry?.dismiss()
        super.onDestroy()
    }
}
