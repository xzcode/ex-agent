package com.exzone.agent.mobile

import android.annotation.SuppressLint
import android.app.AlertDialog
import android.app.Dialog
import android.content.Intent
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.net.Uri
import android.net.http.SslError
import android.os.Bundle
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.WebViewDatabase
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.PopupMenu
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.WindowCompat
import androidx.core.widget.doAfterTextChanged
import java.io.ByteArrayInputStream

/** Native connection management around the server's same-origin, scoped mobile workspace. */
class MainActivity : ComponentActivity() {
    private lateinit var store: ConnectionStore
    private lateinit var root: LinearLayout
    private lateinit var content: FrameLayout
    private var current: SavedConnection? = null
    private var webView: WebView? = null
    private var browserPanel: LinearLayout? = null
    private var status: TextView? = null
    private var progress: ProgressBar? = null
    private var retry: Button? = null
    private var showingConnections = true
    private var changing = false
    private var generation = 0L
    private val dialogs = mutableMapOf<Dialog, () -> Unit>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        store = ConnectionStore(this)
        root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        @Suppress("DEPRECATION")
        root.setOnApplyWindowInsetsListener { view, insets ->
            view.setPadding(insets.systemWindowInsetLeft, insets.systemWindowInsetTop,
                insets.systemWindowInsetRight, insets.systemWindowInsetBottom)
            insets
        }
        content = FrameLayout(this)
        root.addView(content, LinearLayout.LayoutParams(-1, 0, 1f))
        setContentView(root)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = goBack()
        })
        showConnections()
    }

    private val darkTheme: Boolean
        get() = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    private fun color(light: String, dark: String) = Color.parseColor(if (darkTheme) dark else light)
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private fun column() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
    private fun rounded(fill: Int, radius: Int = 16, border: Int? = null) = GradientDrawable().apply {
        setColor(fill); cornerRadius = dp(radius).toFloat()
        border?.let { setStroke(dp(1), it) }
    }
    private fun card() = column().apply { tag = "surface"; setPadding(dp(20), dp(16), dp(20), dp(20)) }
    private fun cardLayout() = LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(16) }
    private fun text(value: String, size: Float = 16f) = TextView(this).apply {
        text = value; textSize = size; setTextColor(color("#20212D", "#F5F4FA")); setPadding(0, dp(6), 0, dp(6))
    }
    private fun button(label: Int, action: () -> Unit) = Button(this).apply {
        tag = "secondary-action"; text = getString(label); isAllCaps = false; minHeight = dp(48)
        setPadding(dp(16), dp(8), dp(16), dp(8)); setOnClickListener { if (!changing) action() }
    }

    private fun applySystemBarAppearance() {
        WindowCompat.getInsetsController(window, root).apply {
            isAppearanceLightStatusBars = !darkTheme
            isAppearanceLightNavigationBars = !darkTheme
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && ::root.isInitialized) applySystemBarAppearance()
    }

    private fun applyNativeTheme() {
        root.setBackgroundColor(color("#F4F4FA", "#12131D"))
        applySystemBarAppearance()
        fun apply(view: View) {
            // The web workspace owns its own theme and state. Never reload it for a native palette change.
            if (view is WebView) return
            if (view is TextView) view.setTextColor(color("#20212D", "#F5F4FA"))
            when (view.tag) {
                "surface" -> view.background = rounded(color("#FFFFFF", "#1D1E2A"), 22)
                "toolbar" -> view.setBackgroundColor(color("#FFFFFF", "#1D1E2A"))
                "muted" -> (view as TextView).setTextColor(color("#61677C", "#B4B7CA"))
                "error" -> (view as TextView).setTextColor(color("#B42333", "#FFB4AB"))
                "field" -> (view as EditText).apply {
                    setHintTextColor(color("#73788B", "#A8ADC1"))
                    backgroundTintList = null
                    background = rounded(color("#F6F7FB", "#282A39"), 12, color("#DFE2ED", "#44485D"))
                }
                "primary-action", "secondary-action" -> (view as Button).apply {
                    val primary = tag == "primary-action"
                    val fill = if (primary) color("#6953D9", "#B5A5FF") else color("#F0EDFF", "#302B4A")
                    setTextColor(if (primary) color("#FFFFFF", "#21174D") else color("#5540BE", "#D1C7FF"))
                    backgroundTintList = null
                    background = RippleDrawable(ColorStateList.valueOf(color("#226953D9", "#33FFFFFF")), rounded(fill, 14), null)
                    stateListAnimator = null
                }
            }
            if (view is ViewGroup) for (index in 0 until view.childCount) apply(view.getChildAt(index))
        }
        apply(root)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyNativeTheme()
    }
    private fun showConnections() {
        cancelDialogs()
        showingConnections = true
        browserPanel?.visibility = View.GONE
        content.findViewWithTag<View>("connections")?.let(content::removeView)
        val body = column().apply { setPadding(dp(20), dp(20), dp(20), dp(32)) }
        val introduction = card()
        val brand = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        val mark = ImageView(this).apply {
            setImageResource(com.exzone.agent.mobile.R.drawable.brand_icon)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        brand.addView(mark, LinearLayout.LayoutParams(dp(56), dp(56)).apply { marginEnd = dp(14) })
        brand.addView(text(getString(R.string.app_name), 28f).apply { setTypeface(null, Typeface.BOLD) }, LinearLayout.LayoutParams(0, -2, 1f))
        introduction.addView(brand)
        introduction.addView(text(getString(R.string.connection_intro), 19f).apply { setPadding(0, dp(16), 0, dp(6)) })
        introduction.addView(text(getString(R.string.connection_help), 15f).apply { tag = "muted" })
        body.addView(introduction, cardLayout())
        if (webView != null) body.addView(button(R.string.return_workspace) { showBrowser() })
        val profiles = store.all()
        if (profiles.isNotEmpty()) body.addView(text(getString(R.string.saved_connections), 18f).apply { setTypeface(null, Typeface.BOLD) })
        profiles.forEach { profile ->
            val saved = card()
            saved.addView(text(profile.name, 18f).apply { setTypeface(null, Typeface.BOLD) })
            saved.addView(text(profile.address.origin, 14f).apply { tag = "muted" })
            val row = LinearLayout(this)
            row.addView(button(if (profile.id == current?.id) R.string.return_workspace else R.string.connect) { requestConnection(profile) }, LinearLayout.LayoutParams(0, -2, 1f))
            row.addView(button(R.string.forget) {
                confirm(R.string.forget, R.string.forget_notice) {
                    if (current?.address == profile.address || store.ownership.canReuse(profile.address)) {
                        clearSession { store.remove(profile.id); showConnections() }
                    } else { store.remove(profile.id); showConnections() }
                }
            })
            saved.addView(row)
            body.addView(saved, cardLayout())
        }
        val form = card()
        form.addView(text(getString(R.string.new_connection), 18f).apply { setTypeface(null, Typeface.BOLD) })
        val name = EditText(this).apply {
            tag = "field"
            hint = getString(R.string.connection_name); contentDescription = hint
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            isSingleLine = true; minHeight = dp(52); setPadding(dp(14), dp(10), dp(14), dp(10))
        }
        val address = EditText(this).apply {
            tag = "field"
            hint = getString(R.string.connection_placeholder)
            contentDescription = getString(R.string.connection_address)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            isSingleLine = true; minHeight = dp(52); setPadding(dp(14), dp(10), dp(14), dp(10))
        }
        val validation = text("", 14f).apply {
            tag = "error"; visibility = View.GONE
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        fun clearValidation() { validation.text = ""; validation.visibility = View.GONE; name.error = null; address.error = null }
        name.doAfterTextChanged { clearValidation() }
        address.doAfterTextChanged { clearValidation() }
        fun invalid(field: EditText, message: Int) {
            val explanation = getString(message)
            validation.text = explanation; validation.visibility = View.VISIBLE
            field.error = explanation; field.requestFocus()
        }
        form.addView(text(getString(R.string.connection_name), 14f)); form.addView(name)
        form.addView(text(getString(R.string.connection_address), 14f).apply { setPadding(0, dp(14), 0, dp(6)) }); form.addView(address)
        form.addView(validation)
        form.addView(button(R.string.save_connect) {
            val parsed = ConnectionAddress.parse(address.text.toString())
            when {
                name.text.toString().isBlank() -> invalid(name, R.string.invalid_name)
                parsed == null -> invalid(address, R.string.invalid_address)
                else -> requestConnection(store.save(name.text.toString(), parsed))
            }
        }.apply { tag = "primary-action"; minHeight = dp(52) }, LinearLayout.LayoutParams(-1, -2).apply { topMargin = dp(16) })
        body.addView(form, cardLayout())
        body.addView(text(getString(R.string.clear_notice), 13f).apply { tag = "muted" })
        body.addView(text(getString(R.string.preview_build, BuildConfig.VERSION_NAME, BuildConfig.BUILD_REVISION.take(8)), 12f).apply { tag = "muted" })
        content.addView(ScrollView(this).apply { tag = "connections"; isFillViewport = true; addView(body) }, FrameLayout.LayoutParams(-1, -1))
        applyNativeTheme()
    }

    private fun requestConnection(profile: SavedConnection) {
        if (current?.address == profile.address && webView != null) { showBrowser(); return }
        if (current != null) confirm(R.string.connect, R.string.clear_notice) { connect(profile) } else connect(profile)
    }

    private fun connect(profile: SavedConnection) {
        if (webView == null && store.ownership.canReuse(profile.address)) {
            disposeBrowser(); current = profile; createBrowser(profile); showBrowser()
            return
        }
        clearSession {
            if (store.ownership.claimEmptyJar(profile.address)) { current = profile; createBrowser(profile); showBrowser() }
            else { showConnections(); Toast.makeText(this, R.string.storage_failed, Toast.LENGTH_LONG).show() }
        }
    }

    private fun showBrowser() {
        if (browserPanel == null) return
        showingConnections = false
        content.findViewWithTag<View>("connections")?.visibility = View.GONE
        browserPanel?.visibility = View.VISIBLE
    }

    private fun clearSession(after: () -> Unit) {
        if (changing) return
        if (!store.ownership.invalidateBeforeClearing()) {
            Toast.makeText(this, R.string.storage_failed, Toast.LENGTH_LONG).show()
            return
        }
        changing = true
        val epoch = ++generation
        cancelDialogs()
        disposeBrowser()
        current = null
        content.removeAllViews()
        content.addView(text(getString(R.string.clearing)).apply { gravity = Gravity.CENTER }, FrameLayout.LayoutParams(-1, -1))
        WebStorage.getInstance().deleteAllData()
        WebViewDatabase.getInstance(this).clearHttpAuthUsernamePassword()
        CookieManager.getInstance().removeAllCookies {
            CookieManager.getInstance().flush()
            if (isFinishing || isDestroyed || epoch != generation) return@removeAllCookies
            changing = false
            content.removeAllViews()
            after()
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createBrowser(profile: SavedConnection) {
        val epoch = generation
        val panel = column()
        browserPanel = panel
        val toolbar = LinearLayout(this).apply { tag = "toolbar"; gravity = Gravity.CENTER_VERTICAL; setPadding(dp(8), 0, dp(8), 0) }
        toolbar.addView(button(R.string.back) { goBack() }.apply {
            text = "‹"; textSize = 28f; contentDescription = getString(R.string.back); minWidth = 0
        }, LinearLayout.LayoutParams(dp(48), dp(52)))
        val heading = column()
        heading.addView(text(profile.name, 16f).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END; setPadding(0, 0, 0, 0) })
        heading.addView(text(profile.address.origin, 11f).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END; setPadding(0, 0, 0, 0) })
        toolbar.addView(heading, LinearLayout.LayoutParams(0, -2, 1f))
        val more = button(R.string.more_actions) {}.apply { text = "⋮"; textSize = 24f; minWidth = 0; contentDescription = getString(R.string.more_actions) }
        more.setOnClickListener {
            if (!changing) PopupMenu(this, more).apply {
                menu.add(0, 1, 0, R.string.connections)
                menu.add(0, 2, 1, R.string.reload)
                menu.add(0, 3, 2, R.string.disconnect)
                setOnMenuItemClickListener { item ->
                    when (item.itemId) {
                        1 -> { cancelDialogs(); showConnections() }
                        2 -> confirm(R.string.reload, R.string.reload_notice) { retryPage() }
                        3 -> confirm(R.string.disconnect, R.string.disconnect_notice) { clearSession { showConnections() } }
                    }; true
                }
                show()
            }
        }
        toolbar.addView(more, LinearLayout.LayoutParams(dp(48), dp(52)))
        panel.addView(toolbar)
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply { isIndeterminate = true }
        panel.addView(progress, LinearLayout.LayoutParams(-1, dp(3)))
        status = text(getString(R.string.opening), 13f).apply { setPadding(dp(16), dp(6), dp(16), dp(6)); accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        panel.addView(status)
        retry = button(R.string.retry) { retryPage() }.apply { visibility = View.GONE }
        panel.addView(retry)
        val view = WebView(this)
        webView = view
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            @Suppress("DEPRECATION")
            allowFileAccessFromFileURLs = false
            @Suppress("DEPRECATION")
            allowUniversalAccessFromFileURLs = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            javaScriptCanOpenWindowsAutomatically = false
            setSupportMultipleWindows(false)
            mediaPlaybackRequiresUserGesture = true
            safeBrowsingEnabled = true
            builtInZoomControls = true
            displayZoomControls = false
            userAgentString += " EXAgentMobile/${BuildConfig.VERSION_NAME}"
        }
        view.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        CookieManager.getInstance().setAcceptCookie(true)
        CookieManager.getInstance().setAcceptThirdPartyCookies(view, false)
        fun active() = webView === view && generation == epoch && !isDestroyed
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(v: WebView, request: WebResourceRequest): Boolean {
                if (!active()) return true
                val url = request.url.toString()
                if (profile.address.allows(url)) return false
                if (request.isForMainFrame && request.hasGesture() && ConnectionAddress.isExternalHttps(url)) openExternal(url)
                else Toast.makeText(this@MainActivity, R.string.blocked_link, Toast.LENGTH_SHORT).show()
                return true
            }
            override fun shouldInterceptRequest(v: WebView, request: WebResourceRequest): WebResourceResponse? {
                if (profile.address.allows(request.url.toString())) return null
                return WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
            }
            override fun onPageStarted(v: WebView, url: String, favicon: android.graphics.Bitmap?) {
                if (!active()) return
                cancelDialogs()
                if (!profile.address.allows(url)) { v.stopLoading(); failed(R.string.blocked_link); return }
                progress?.visibility = View.VISIBLE
                status?.apply { text = getString(R.string.opening); visibility = View.VISIBLE }
                retry?.visibility = View.GONE
            }
            override fun onPageFinished(v: WebView, url: String) {
                if (!active() || !profile.address.allows(url) || retry?.visibility == View.VISIBLE) return
                // Display capabilities only: this does not expose native commands or files.
                // Check the live document as well as the callback URL to reject navigation races.
                val origin = org.json.JSONObject.quote(profile.address.origin)
                v.evaluateJavascript("""
                    (() => {
                        if (window.top !== window || location.origin !== $origin) return;
                        if (!Object.prototype.hasOwnProperty.call(window, '__EX_AGENT_NATIVE_CAPABILITIES__')) {
                            Object.defineProperty(window, '__EX_AGENT_NATIVE_CAPABILITIES__', {
                                value: Object.freeze({version: 1, platform: 'android', conversationExport: 'preview', externalLinks: 'preview'}),
                                writable: false, configurable: false
                            });
                        }
                    })();
                """.trimIndent(), null)
                progress?.visibility = View.GONE; status?.visibility = View.GONE
                CookieManager.getInstance().flush()
            }
            override fun onReceivedError(v: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (active() && request.isForMainFrame) failed(R.string.connection_failed)
            }
            override fun onReceivedHttpError(v: WebView, request: WebResourceRequest, response: WebResourceResponse) {
                if (active() && request.isForMainFrame) failed(R.string.connection_failed)
            }
            override fun onReceivedSslError(v: WebView, handler: SslErrorHandler, error: SslError) {
                handler.cancel()
                if (active()) failed(R.string.tls_failed)
            }
            override fun onRenderProcessGone(v: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (active()) { cancelDialogs(); panel.removeView(v); v.destroy(); webView = null; failed(R.string.process_failed) }
                return true
            }
        }
        view.webChromeClient = object : WebChromeClient() {
            override fun onJsAlert(v: WebView, url: String, message: String, result: JsResult): Boolean {
                if (!active() || !profile.address.allows(url)) result.cancel() else javascriptDialog(v, message, result, false)
                return true
            }
            override fun onJsConfirm(v: WebView, url: String, message: String, result: JsResult): Boolean {
                if (!active() || !profile.address.allows(url)) result.cancel() else javascriptDialog(v, message, result, true)
                return true
            }
            override fun onPermissionRequest(request: PermissionRequest) { request.deny() }
        }
        view.setDownloadListener { url, _, _, _, _ -> if (active() && profile.address.allows(url)) openExternal(url) }
        panel.addView(view, LinearLayout.LayoutParams(-1, 0, 1f))
        content.addView(panel, FrameLayout.LayoutParams(-1, -1))
        applyNativeTheme()
        val webViewMajor = WebView.getCurrentWebViewPackage()?.versionName?.substringBefore('.')?.toIntOrNull()
        if (webViewMajor != null && webViewMajor < 111) { failed(R.string.webview_update); return }
        view.loadUrl(profile.address.entryUrl)
    }

    private fun failed(message: Int) {
        progress?.visibility = View.GONE
        status?.apply { text = getString(message); visibility = View.VISIBLE }
        retry?.visibility = View.VISIBLE
    }

    private fun retryPage() {
        val profile = current ?: return
        cancelDialogs()
        val major = WebView.getCurrentWebViewPackage()?.versionName?.substringBefore('.')?.toIntOrNull()
        if (major != null && major < 111) { failed(R.string.webview_update); return }
        if (webView != null) webView?.let {
            val target = profile.address.reloadUrl(it.url)
            if (it.url == target) it.reload() else it.loadUrl(target)
        }
        else { disposeBrowser(); createBrowser(profile); showBrowser() }
    }

    private fun javascriptDialog(view: WebView, message: String, result: JsResult, decision: Boolean) {
        var resolved = false
        lateinit var dialog: AlertDialog
        fun resolve(accepted: Boolean) {
            if (resolved) return
            resolved = true
            dialogs.remove(dialog)
            if (accepted && webView === view) result.confirm() else result.cancel()
        }
        val builder = AlertDialog.Builder(this).setTitle(R.string.app_name).setMessage(message)
            .setPositiveButton(R.string.confirm) { _, _ -> resolve(true) }
            .setOnCancelListener { resolve(false) }
        if (decision) builder.setNegativeButton(R.string.cancel) { _, _ -> resolve(false) }
        dialog = builder.create()
        dialog.setOnDismissListener { resolve(false) }
        dialogs[dialog] = { resolve(false) }
        dialog.show()
    }

    private fun openExternal(value: String) {
        if (!ConnectionAddress.isExternalHttps(value)) return
        val dialog = AlertDialog.Builder(this).setTitle(R.string.external_link)
            .setMessage(getString(R.string.external_notice) + "\n\n" + value)
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton(R.string.open_browser) { _, _ ->
                try { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(value)).addCategory(Intent.CATEGORY_BROWSABLE)) }
                catch (_: android.content.ActivityNotFoundException) { Toast.makeText(this, R.string.blocked_link, Toast.LENGTH_SHORT).show() }
            }.create()
        dialog.setOnDismissListener { dialogs.remove(dialog) }
        dialogs[dialog] = {}
        dialog.show()
    }

    private fun confirm(title: Int, message: Int, action: () -> Unit) {
        val dialog = AlertDialog.Builder(this).setTitle(title).setMessage(message)
            .setNegativeButton(R.string.cancel, null).setPositiveButton(R.string.confirm) { _, _ -> action() }.create()
        dialog.setOnDismissListener { dialogs.remove(dialog) }
        dialogs[dialog] = {}
        dialog.show()
    }

    private fun cancelDialogs() {
        dialogs.toMap().forEach { (dialog, cancel) -> cancel(); dialog.dismiss() }
        dialogs.clear()
    }

    private fun disposeBrowser() {
        webView?.let { view -> view.stopLoading(); (view.parent as? ViewGroup)?.removeView(view); view.removeAllViews(); view.destroy() }
        browserPanel?.let(content::removeView)
        webView = null; browserPanel = null; status = null; progress = null; retry = null
    }

    private fun goBack() {
        if (changing) return
        cancelDialogs()
        if (!showingConnections && webView?.canGoBack() == true) webView?.goBack()
        else if (!showingConnections) showConnections()
        else if (webView != null) showBrowser()
        else finish()
    }

    override fun onPause() { cancelDialogs(); webView?.onPause(); CookieManager.getInstance().flush(); super.onPause() }
    override fun onResume() { super.onResume(); webView?.onResume() }
    override fun onDestroy() {
        ++generation
        cancelDialogs(); disposeBrowser(); super.onDestroy()
    }
}
