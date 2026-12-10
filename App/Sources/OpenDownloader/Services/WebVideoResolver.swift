import CoreBridge
import Foundation
import WebKit

/// Browser sementara untuk halaman yang baru memasang sumber video setelah JavaScript berjalan.
nonisolated final class WebVideoResolver: BrowserMediaResolver {
    private let timeout: Duration

    init(timeout: Duration = .seconds(12)) {
        self.timeout = timeout
    }

    func resolve(pageUrl: String) async -> BrowserMedia? {
        let fragment = URL(string: pageUrl)?.fragment(percentEncoded: true) ?? ""
        let scopeToAnchor = !fragment.isEmpty && !fragment.hasPrefix(":~:") && !isPageUrl(url: pageUrl)
        switch await WebVideoScan.find(pageUrl: pageUrl, timeout: timeout, scopeToAnchor: scopeToAnchor) {
        case .media(let media):
            return media
        case .ampPlayerPage(let player):
            // Satu kali buka dokumen pemutar yang dideklarasikan amp-video-iframe.
            if case .media(let media) = await WebVideoScan.find(
                pageUrl: player.url, timeout: timeout, playerAgent: player.userAgent
            ) {
                return media
            }
            return nil
        case nil:
            return nil
        }
    }

    @MainActor
    func choices(on page: URL) async -> [WebVideoChoice] {
        let candidates = await WebVideoScan.scan(pageUrl: page.absoluteString, timeout: .seconds(4), collectVideos: true)
        var resolved = [BrowserMedia?](repeating: nil, count: candidates.count)
        await withTaskGroup(of: (Int, BrowserMedia?).self) { group in
            for (index, candidate) in candidates.enumerated() {
                switch candidate {
                case .media(let media):
                    resolved[index] = media
                case .ampPlayerPage(let player):
                    group.addTask {
                        let result = await WebVideoScan.find(
                            pageUrl: player.url, timeout: .seconds(4), playerAgent: player.userAgent)
                        if case .media(let media) = result { return (index, media) }
                        return (index, nil)
                    }
                }
            }
            for await (index, media) in group {
                resolved[index] = media
            }
        }
        var seen = Set<URL>()
        return resolved.compactMap { media in
            guard let media, let url = URLInput.parse(media.url).first,
                  url != page, seen.insert(url).inserted
            else { return nil }
            return WebVideoChoice(url: url, userAgent: media.userAgent)
        }
    }
}

nonisolated struct WebVideoChoice: Identifiable, Sendable {
    let url: URL
    let userAgent: String

    var id: URL { url }
    var title: String {
        let name = url.lastPathComponent
        if name.isEmpty { return url.host ?? url.absoluteString }
        if isPageUrl(url: url.absoluteString), let host = url.host {
            return "\(host) · \(name)"
        }
        return name
    }
}

private nonisolated enum WebVideoCandidate: Sendable {
    case media(BrowserMedia)
    case ampPlayerPage(BrowserMedia)
}

private final class WebVideoScan: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    private static let handler = "videoSource"
    private var media: BrowserMedia?
    private var playerFrame: BrowserMedia?
    private var ampVideo: BrowserMedia?
    private var ampPlayerPage: BrowserMedia?
    private var playerAgent: String?
    private var collectVideos = false
    private var stopCollection = false
    private var choices: [WebVideoCandidate] = []
    private var seen = Set<URL>()

    static func find(
        pageUrl: String, timeout: Duration, scopeToAnchor: Bool = false, playerAgent: String? = nil
    ) async -> WebVideoCandidate? {
        await scan(pageUrl: pageUrl, timeout: timeout, scopeToAnchor: scopeToAnchor, playerAgent: playerAgent).first
    }

    static func scan(
        pageUrl: String, timeout: Duration, scopeToAnchor: Bool = false, playerAgent: String? = nil,
        collectVideos: Bool = false
    ) async -> [WebVideoCandidate] {
        guard let url = URL(string: pageUrl), ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
              url.host(percentEncoded: false) != nil
        else { return [] }

        let scan = WebVideoScan()
        scan.playerAgent = playerAgent
        scan.collectVideos = collectVideos
        let world = WKContentWorld.world(name: "OpenDownloaderVideoScan")
        let controller = WKUserContentController()
        controller.add(scan, contentWorld: world, name: handler)
        controller.addUserScript(WKUserScript(
            source: "const scopeToAnchor = \(scopeToAnchor), collectVideos = \(collectVideos); \n" + script,
            injectionTime: .atDocumentStart, forMainFrameOnly: scopeToAnchor, in: world))
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.mediaTypesRequiringUserActionForPlayback = []
        configuration.userContentController = controller
        let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 1024, height: 768), configuration: configuration)
        if let playerAgent {
            view.customUserAgent = playerAgent
        }
        if collectVideos || playerAgent != nil {
            view.navigationDelegate = scan
        }
        defer {
            view.stopLoading()
            controller.removeScriptMessageHandler(forName: handler, contentWorld: world)
            // Hentikan media yang sudah bermain ketika tugas selesai atau dibatalkan.
            view.loadHTMLString("", baseURL: nil)
        }
        view.load(URLRequest(url: url))

        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: timeout)
        while clock.now < deadline, !Task.isCancelled, !scan.stopCollection {
            if let media = scan.media { return [.media(media)] }
            do { try await Task.sleep(for: .milliseconds(200)) }
            catch { return [] }
        }
        guard !Task.isCancelled else { return [] }
        if collectVideos { return scan.choices }
        if let media = scan.media { return [.media(media)] }
        if let frame = scan.playerFrame, frame.url != url.absoluteString { return [.media(frame)] }
        if let ampVideo = scan.ampVideo, ampVideo.url != url.absoluteString { return [.media(ampVideo)] }
        if let player = scan.ampPlayerPage, player.url != url.absoluteString { return [.ampPlayerPage(player)] }
        return []
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard media == nil, let body = message.body as? [String: String],
              let rawURL = body["url"], rawURL.utf8.count <= URLInput.maxLength,
              let url = URLInput.parse(rawURL).first, let agent = body["agent"]
        else { return }
        let candidate = BrowserMedia(url: url.absoluteString, userAgent: agent)
        if collectVideos {
            if choices.count < 24, seen.insert(url).inserted {
                choices.append(body["kind"] == "ampPlayerPage" ? .ampPlayerPage(candidate) : .media(candidate))
            }
            return
        }
        switch body["kind"] {
        case "playerFrame":
            if playerFrame == nil { playerFrame = candidate }
        case "ampVideo":
            if ampVideo == nil { ampVideo = candidate }
        case "ampPlayerPage":
            if ampPlayerPage == nil { ampPlayerPage = candidate }
        default:
            media = candidate
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        if collectVideos, navigationResponse.isForMainFrame,
           let type = navigationResponse.response.mimeType?.lowercased(),
           type != "text/html", type != "application/xhtml+xml" {
            stopCollection = true
            return .cancel
        }
        guard navigationResponse.isForMainFrame, let playerAgent,
              let response = navigationResponse.response as? HTTPURLResponse,
              (200..<300).contains(response.statusCode), let url = response.url,
              let mime = response.mimeType?.lowercased(),
              mime.hasPrefix("video/") || [
                  "application/dash+xml", "application/vnd.apple.mpegurl", "application/x-mpegurl",
                  "application/mpegurl", "audio/mpegurl", "audio/x-mpegurl",
              ].contains(mime)
        else { return .allow }

        // URL player bisa langsung membalas data video meski path-nya tidak punya ekstensi.
        media = BrowserMedia(url: url.absoluteString, userAgent: playerAgent)
        return .cancel
    }

    private static let script = #"""
        (() => {
          const prepared = new WeakSet();
          const encrypted = new WeakSet();
          let sent = false;
          let sentPlayerFrame = false;
          let sentAMPVideo = false;
          let sentAMPPlayerPage = false;
          const timer = setInterval(scan, 250);
          const mediaPath = /\.(mp4|m4v|webm|mov|mkv|ogv|m3u8|mpd)(?:[?#]|$)/i;
          const youtubeID = /^[A-Za-z0-9_-]{11}$/;
          const vimeoID = /^[0-9]{1,20}$/;
          const dailymotionID = /^[A-Za-z0-9]{1,32}$/;
          const ampPlayers = 'amp-video, amp-video-iframe, amp-youtube, amp-vimeo, amp-dailymotion';
          const reported = new Set();

          function report(url, kind) {
            if (collectVideos) {
              if (reported.has(url)) return;
              reported.add(url);
            }
            window.webkit.messageHandlers.videoSource.postMessage({url, agent: navigator.userAgent, kind});
          }

          function documents(root, inScope) {
            // srcdoc/about:blank bisa ditulis ulang tanpa injeksi script baru oleh WebKit.
            return [root, ...Array.from(root.querySelectorAll('iframe')).filter(inScope).flatMap(frame =>
              frame.contentDocument && (!collectVideos || !frame.closest(ampPlayers))
                ? documents(frame.contentDocument, () => true) : [])];
          }

          function anchorScope() {
            const fragment = location.hash.slice(1).split(':~:', 1)[0];
            let id;
            try { id = decodeURIComponent(fragment); } catch { return; }
            if (!id) return;
            const anchor = document.getElementById(id) ??
              [...document.getElementsByName(id)].find(element => element.localName === 'a');
            if (!anchor) return;
            const headings = 'h1, h2, h3, h4, h5, h6';
            const heading = anchor.closest(headings);
            if (!heading && anchor.localName !== 'a') return element => anchor.contains(element);

            const start = heading || anchor;
            const container = start.closest('section, article, main') || document.body;
            const follows = (first, second) =>
              Boolean(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING);
            const end = [...container.querySelectorAll(headings)].find(
              next => (!heading || next.tagName <= heading.tagName) && follows(start, next));
            return element => container.contains(element) && follows(start, element) && (!end || follows(element, end));
          }

          function scan() {
            if (sent) return;
            const topScope = scopeToAnchor ? anchorScope() : () => true;
            if (!topScope) return;
            for (const doc of documents(document, topScope)) {
              const inScope = doc === document ? topScope : () => true;
              const videos = [...doc.querySelectorAll('video')]
                .filter(video => inScope(video) && (!collectVideos || !video.closest(ampPlayers)));
              for (const video of videos) {
                const url = inspect(video, videos.length);
                if (!url) continue;
                report(url, 'media');
                if (!collectVideos) {
                  sent = true;
                  clearInterval(timer);
                  return;
                }
              }
              const frames = [...doc.querySelectorAll('iframe[src]')]
                .filter(frame => inScope(frame) && (!collectVideos || !frame.closest(ampPlayers)));
              if (collectVideos || !sentPlayerFrame) {
                for (const frame of frames.filter(frame => isPlayerFrame(frame.src))) {
                  sentPlayerFrame = true;
                  report(frame.src, 'playerFrame');
                  if (!collectVideos) break;
                }
              }
              if (collectVideos || (!sentPlayerFrame && !sentAMPVideo)) {
                for (const {url, kind} of scanAMP(doc, inScope)) {
                  if (kind === 'ampPlayerPage') {
                    if (collectVideos || !sentAMPPlayerPage) postPlayerPage(url);
                  } else {
                    sentAMPVideo = true;
                    report(url, 'ampVideo');
                    if (!collectVideos) break;
                  }
                }
              }
              if (scopeToAnchor && !sentPlayerFrame && !sentAMPVideo && !sentAMPPlayerPage) {
                const url = frames.map(frame => resolveHTTP(frame, frame.getAttribute('src'))).find(Boolean);
                if (url) postPlayerPage(url);
              }
            }
          }

          function* scanAMP(doc, inScope) {
            for (const element of doc.querySelectorAll(ampPlayers)) {
              if (!inScope(element)) continue;
              if (element.localName === 'amp-video' || element.localName === 'amp-video-iframe') {
                const src = resolveHTTP(element, element.getAttribute('src'));
                const direct = src && (element.localName === 'amp-video' || mediaPath.test(src) || isPlayerFrame(src));
                const media = direct ? src : [...element.querySelectorAll(':scope > source[src]')]
                  .map(source => resolveHTTP(source, source.getAttribute('src'))).find(Boolean);
                if (media) yield {url: media, kind: 'ampVideo'};
                else if (src) yield {url: src, kind: 'ampPlayerPage'};
                continue;
              }
              const id = element.getAttribute('data-videoid')?.trim();
              if (!id) continue;
              if (element.localName === 'amp-youtube' && youtubeID.test(id)) {
                yield {url: 'https://www.youtube.com/embed/' + id, kind: 'ampVideo'};
              } else if (element.localName === 'amp-vimeo' && vimeoID.test(id)) {
                yield {url: 'https://player.vimeo.com/video/' + id, kind: 'ampVideo'};
              } else if (element.localName === 'amp-dailymotion' && dailymotionID.test(id)) {
                yield {url: 'https://www.dailymotion.com/embed/video/' + id, kind: 'ampVideo'};
              }
            }
          }

          function postPlayerPage(url) {
            sentAMPPlayerPage = true;
            report(url, 'ampPlayerPage');
          }

          function resolveHTTP(element, value) {
            if (!value?.trim()) return;
            try {
              const url = new URL(value, element.baseURI);
              if ((url.protocol === 'https:' || url.protocol === 'http:') && !url.username && !url.password) {
                return url.href;
              }
            } catch {}
          }

          function isPlayerFrame(src) {
            if (/^https:\/\/player\.vimeo\.com\/video\/[0-9]{1,20}\/?(?:[?#]|$)/i.test(src) ||
                /^https:\/\/(?:www\.)?youtube(?:-nocookie)?\.com\/embed\/[A-Za-z0-9_-]{11}\/?(?:[?#]|$)/.test(src) ||
                /^https:\/\/(?:www\.)?dailymotion\.com\/embed\/video\/[A-Za-z0-9]{1,32}\/?(?:[?#]|$)/.test(src)) return true;
            if (!/^https:\/\/geo\.dailymotion\.com\/player(?:\/[A-Za-z0-9]+)?\.html\?/.test(src)) return false;
            return dailymotionID.test(new URL(src).searchParams.get('video') ?? '');
          }

          function inspect(video, count) {
            if (!prepared.has(video)) {
              prepared.add(video);
              video.addEventListener('encrypted', () => encrypted.add(video));
              video.addEventListener('webkitneedkey', () => encrypted.add(video));
              video.preload = 'auto';
              video.muted = true;
              video.play()?.catch(() => {});
            }
            if (video.mediaKeys || encrypted.has(video)) return false;
            const ready = video.readyState >= 1 && video.videoWidth > 0;
            const source = [...video.querySelectorAll('source[src]')].find(item =>
              mediaPath.test(item.src) && (!item.type || video.canPlayType(item.type)));
            const direct = video.currentSrc || video.src || source?.src || '';
            const manifest = ready && direct.startsWith('blob:') && count === 1
              ? video.ownerDocument.defaultView?.performance.getEntriesByType('resource')
                  .find(entry => /\.(m3u8|mpd)(?:[?#]|$)/i.test(entry.name))?.name
              : undefined;
            const url = manifest || direct;
            if (!/^https?:\/\//i.test(url) || (!ready && !mediaPath.test(url))) return false;
            return url;
          }
        })();
        """#
}
