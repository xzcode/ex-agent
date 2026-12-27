import Foundation
import SwiftUI
import WebKit

struct BrowserDialog: Identifiable {
    let id = UUID()
    let message: String
    let decision: Bool
    let finish: (Bool) -> Void
}

struct ExternalLink: Identifiable {
    let id = UUID()
    let url: URL
}

@MainActor
final class WorkspaceBrowser: NSObject, ObservableObject, WKNavigationDelegate, WKUIDelegate {
    let profile: SavedConnection
    let address: ConnectionAddress
    let webView: WKWebView
    @Published private(set) var loading = true
    @Published private(set) var failure: String?
    @Published var externalLink: ExternalLink?
    @Published var dialog: BrowserDialog?
    private var alive = true
    private var resolveDialog: ((Bool) -> Void)?

    init(profile: SavedConnection) {
        self.profile = profile
        self.address = profile.address!
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = true
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.allowsInlineMediaPlayback = true
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        // Read-only presentation capabilities: no native command bridge or additional authority.
        let capabilities = WKUserScript(source: """
            Object.defineProperty(window, '__EX_AGENT_NATIVE_CAPABILITIES__', {
                value: Object.freeze({version: 1, platform: 'ios', conversationExport: 'preview', externalLinks: 'preview'}),
                writable: false, configurable: false
            });
            """, injectionTime: .atDocumentStart, forMainFrameOnly: true)
        configuration.userContentController.addUserScript(capabilities)
        self.webView = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.allowsBackForwardNavigationGestures = true
        webView.scrollView.contentInsetAdjustmentBehavior = .never
        webView.load(URLRequest(url: address.entryURL))
    }

    func invalidate() {
        alive = false
        cancelDialog()
        externalLink = nil
        webView.stopLoading()
        webView.navigationDelegate = nil
        webView.uiDelegate = nil
    }

    func reload() {
        guard alive else { return }
        cancelDialog(); failure = nil; loading = true
        let target = address.reloadURL(webView.url)
        if webView.url == target { webView.reload() }
        else { webView.load(URLRequest(url: target)) }
    }

    func goBack() { if alive && webView.canGoBack { webView.goBack() } }

    func cancelDialog() {
        let finish = resolveDialog
        resolveDialog = nil
        dialog = nil
        externalLink = nil
        finish?(false)
    }

    private func presentDialog(message: String, decision: Bool, completion: @escaping (Bool) -> Void) {
        cancelDialog()
        var finished = false
        let resolver: (Bool) -> Void = { [weak self] accepted in
            guard !finished else { return }
            finished = true
            let valid = self?.alive == true
            self?.resolveDialog = nil
            self?.dialog = nil
            completion(accepted && valid)
        }
        resolveDialog = resolver
        dialog = BrowserDialog(message: message, decision: decision, finish: resolver)
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard alive, self.webView === webView, let url = navigationAction.request.url else { decisionHandler(.cancel); return }
        if address.allows(url) {
            if navigationAction.targetFrame == nil {
                decisionHandler(.cancel)
                if navigationAction.navigationType == .linkActivated && navigationAction.request.httpMethod == "GET" { webView.load(navigationAction.request) }
            }
            else { decisionHandler(.allow) }
        } else {
            if navigationAction.navigationType == .linkActivated && ConnectionAddress.isExternalHTTPS(url) { externalLink = ExternalLink(url: url) }
            decisionHandler(.cancel)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        guard alive, self.webView === webView, let url = navigationResponse.response.url,
              address.allows(url), navigationResponse.canShowMIMEType else { decisionHandler(.cancel); return }
        if navigationResponse.isForMainFrame, let response = navigationResponse.response as? HTTPURLResponse, response.statusCode >= 400 {
            failure = NSLocalizedString("connection_failed", comment: ""); loading = false
            decisionHandler(.cancel); return
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        guard alive, self.webView === webView else { return }
        cancelDialog(); loading = true; failure = nil
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard alive, self.webView === webView else { return }
        loading = false
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(webView, error) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(webView, error) }

    private func failed(_ view: WKWebView, _ error: Error) {
        guard alive, webView === view else { return }
        let value = error as NSError
        if value.domain == NSURLErrorDomain && value.code == NSURLErrorCancelled { return }
        let tls = value.domain == NSURLErrorDomain && [NSURLErrorSecureConnectionFailed, NSURLErrorServerCertificateHasBadDate,
              NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasUnknownRoot,
              NSURLErrorServerCertificateNotYetValid, NSURLErrorClientCertificateRejected].contains(value.code)
        failure = NSLocalizedString(tls ? "tls_failed" : "connection_failed", comment: "")
        loading = false
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        guard alive, self.webView === webView else { return }
        cancelDialog(); loading = false; failure = NSLocalizedString("process_failed", comment: "")
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        guard alive, self.webView === webView, let url = frame.request.url, address.allows(url) else { completionHandler(); return }
        presentDialog(message: message, decision: false) { _ in completionHandler() }
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
        guard alive, self.webView === webView, let url = frame.request.url, address.allows(url) else { completionHandler(false); return }
        presentDialog(message: message, decision: true, completion: completionHandler)
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (String?) -> Void) {
        completionHandler(nil)
    }
}

struct WorkspaceWebView: UIViewRepresentable {
    @ObservedObject var model: WorkspaceBrowser
    func makeUIView(context: Context) -> WKWebView { model.webView }
    func updateUIView(_ view: WKWebView, context: Context) { }
}
