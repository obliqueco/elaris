class HttpFixture {
  public:
    HttpFixture() {
        m_listener = ::socket(AF_INET, SOCK_STREAM, 0);
        if (m_listener < 0) {
            m_error = "could not create local HTTP fixture socket";
            return;
        }
        int reuse = 1;
        setsockopt(m_listener, SOL_SOCKET, SO_REUSEADDR, &reuse, sizeof(reuse));
        sockaddr_in address{};
        address.sin_family = AF_INET;
        address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        address.sin_port = 0;
        if (::bind(m_listener, reinterpret_cast<sockaddr*>(&address), sizeof(address)) != 0 ||
            listen(m_listener, 16) != 0) {
            m_error = "could not start local HTTP fixture server";
            close(m_listener);
            m_listener = -1;
            return;
        }
        socklen_t length = sizeof(address);
        if (getsockname(m_listener, reinterpret_cast<sockaddr*>(&address), &length) != 0) {
            m_error = "could not inspect local HTTP fixture server";
            close(m_listener);
            m_listener = -1;
            return;
        }
        m_base_url = "http://127.0.0.1:" + std::to_string(ntohs(address.sin_port));
        m_accept_thread = std::thread([this] { accept_connections(); });
        m_valid = true;
    }

    ~HttpFixture() {
        m_stopping = true;
        if (m_listener >= 0) {
            shutdown(m_listener, SHUT_RDWR);
            close(m_listener);
        }
        if (m_accept_thread.joinable())
            m_accept_thread.join();
        for (auto& worker : m_workers) {
            if (worker.joinable())
                worker.join();
        }
    }

    std::string url(std::string const& path) const {
        return m_base_url + path;
    }
    bool crossed_connection() const {
        return m_crossed_connection.load();
    }
    bool saw_session_download() const {
        return m_session_download.load();
    }
    bool valid() const {
        return m_valid;
    }
    std::string const& error() const {
        return m_error;
    }

  private:
    void accept_connections() {
        while (!m_stopping) {
            auto client = accept(m_listener, nullptr, nullptr);
            if (client < 0) {
                if (m_stopping)
                    break;
                continue;
            }
#ifdef SO_NOSIGPIPE
            int no_sigpipe = 1;
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &no_sigpipe, sizeof(no_sigpipe));
#endif
            std::lock_guard lock(m_workers_lock);
            m_workers.emplace_back([this, client] { respond(client); });
        }
    }

    static bool send_all(int socket, char const* data, size_t size) {
        while (size > 0) {
#ifdef MSG_NOSIGNAL
            auto written = send(socket, data, size, MSG_NOSIGNAL);
#else
            auto written = send(socket, data, size, 0);
#endif
            if (written <= 0)
                return false;
            data += written;
            size -= static_cast<size_t>(written);
        }
        return true;
    }

    static std::string read_request(int socket) {
        std::string request;
        char buffer[2048];
        while (request.find("\r\n\r\n") == std::string::npos && request.size() < 16384) {
            auto count = recv(socket, buffer, sizeof(buffer), 0);
            if (count <= 0)
                break;
            request.append(buffer, static_cast<size_t>(count));
        }
        return request;
    }

    void respond(int socket) {
        auto request = read_request(socket);
        // Leave the connection available across the other identity's fetch. A fresh socket gets a new token.
        if (request.starts_with("GET /connection ")) {
            static std::atomic<unsigned> connections{};
            auto token = std::to_string(++connections);
            auto const* foreign_cookie = token == "1" ? "session=private" : "session=normal";
            timeval timeout{8, 0};
            if (setsockopt(socket, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout))) {
                close(socket);
                return;
            }
            while (request.starts_with("GET /connection ")) {
                std::string response =
                    "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nContent-Length: " +
                    std::to_string(token.size()) + "\r\n\r\n" + token;
                if (!send_all(socket, response.data(), response.size())) {
                    close(socket);
                    return;
                }
                request = read_request(socket);
                // Also catch a cross-session page load that closes the connection before its fetch.
                if (request.find(foreign_cookie) != std::string::npos)
                    m_crossed_connection = true;
            }
            if (request.empty()) {
                close(socket);
                return;
            }
        }
        auto first_space = request.find(' ');
        auto second_space = first_space == std::string::npos ? std::string::npos : request.find(' ', first_space + 1);
        auto path = first_space == std::string::npos || second_space == std::string::npos
                        ? std::string{}
                        : request.substr(first_space + 1, second_space - first_space - 1);

        if (path == "/privacy/redirect") {
            constexpr std::string_view response = "HTTP/1.1 302 Found\r\nLocation: /privacy/read\r\nCache-Control: "
                                                  "no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }
        constexpr std::string_view service_scope = "/privacy/service/scope/";
        if (path.starts_with(service_scope)) {
            auto route = std::string_view(path).substr(service_scope.size());
            std::string body;
            std::string_view content_type = "text/html";
            if (route == "alpha.js" || route == "beta.js") {
                content_type = "text/javascript";
                body = route == "alpha.js" ? "const owner = 'alpha';\n" : "const owner = 'beta';\n";
                body += R"JS(
const cacheName = 'service-probe';
const tokenURL = new URL('token', self.registration.scope);
self.addEventListener('install', event => {
    event.waitUntil(caches.open(cacheName).then(cache => cache.put(tokenURL, new Response(owner))));
});
self.addEventListener('fetch', event => {
    if (event.request.url === tokenURL.href)
        event.respondWith(caches.match(event.request).then(response => response ?? new Response('missing')));
});
)JS";
            } else if (route == "token") {
                content_type = "text/plain";
                body = "network";
            } else {
                body = R"HTML(<!doctype html><script>
async function probe() {
    const service = navigator.serviceWorker;
    if (!service)
        return 'absent';
    const route = location.pathname.split('/').pop();
    if (route === 'register-alpha' || route === 'register-beta') {
        const script = './' + route.slice('register-'.length) + '.js';
        await service.register(script);
        const registration = await service.ready;
        return registration.active.scriptURL === new URL(script, location.href).href
            ? 'active' : 'wrong-worker';
    }
    const registrations = await service.getRegistrations();
    const data = await caches.match(new URL('token', location.href));
    const token = await (await fetch('./token', {cache: 'no-store'})).text();
    const controller = service.controller?.scriptURL.split('/').pop() ?? 'none';
    return [registrations.length, controller, data ? await data.text() : 'empty', token].join(':');
}
probe().then(result => document.title = result, error => document.title = 'service:' + error.name + ':' + error.message);
</script>)HTML";
            }
            auto response =
                "HTTP/1.1 200 OK\r\nContent-Type: " + std::string(content_type) +
                "\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: " + std::to_string(body.size()) +
                "\r\n\r\n" + body;
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }
        if (path == "/privacy/network-worker.js") {
            std::string body = R"JS(
fetch('/privacy/token').then(r => r.text()).then(token => {
    const request = indexedDB.open("identity", 1);
    request.onsuccess = () => {
        const db = request.result;
        const get = db.transaction("probe").objectStore("probe").get("owner");
        get.onsuccess = () => postMessage(token + ":" + (get.result ?? "empty"));
    };
    request.onerror = () => postMessage("open failed");
});
)JS";
            auto response = "HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nCache-Control: "
                            "no-store\r\nConnection: close\r\nContent-Length: " +
                            std::to_string(body.size()) + "\r\n\r\n" + body;
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }
        if (path == "/worker.js" || path == "/cache-token") {
            static std::atomic<unsigned> requests{};
            bool worker = path == "/worker.js";
            std::string body =
                worker ? "let count=0; onconnect=e=>e.ports[0].postMessage(++count);" : std::to_string(++requests);
            std::string response = "HTTP/1.1 200 OK\r\nContent-Type: ";
            response += worker ? "text/javascript\r\nCache-Control: no-store"
                               : "text/plain\r\nCache-Control: public, max-age=3600";
            response += "\r\nConnection: close\r\nContent-Length: " + std::to_string(body.size()) + "\r\n\r\n" + body;
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }
        if (path.starts_with("/privacy/")) {
            auto headers = request.substr(0, request.find("\r\n\r\n"));
            std::transform(headers.begin(), headers.end(), headers.begin(),
                           [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
            auto cookie = headers.find("\r\ncookie:");
            auto cookie_line = cookie == std::string::npos
                                   ? std::string{}
                                   : headers.substr(cookie, headers.find("\r\n", cookie + 2) - cookie);
            auto received = cookie_line.find("session=") == std::string::npos ? "empty" : "unexpected";
            auto value = cookie_line.find("session=");
            if (value != std::string::npos && cookie_line.find("session=", value + 1) == std::string::npos) {
                auto token = cookie_line.substr(value, cookie_line.find(';', value) - value);
                if (token == "session=normal")
                    received = "normal";
                if (token == "session=private")
                    received = "private";
            }
            std::string response = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n"
                                   "Cache-Control: no-store\r\nConnection: close\r\n";
            std::string body = "<!doctype html><script>";
            if (path == "/privacy/normal" || path == "/privacy/private") {
                auto const value = path.substr(std::string("/privacy/").size());
                response += "Set-Cookie: session=" + value + "; Path=/; Max-Age=3600; HttpOnly\r\n";
                body += "localStorage.setItem('session','" + value +
                        "');"
                        "sessionStorage.setItem('session','" +
                        value + "');";
            }
            body += std::string("document.title = '") + received +
                    ":' + (localStorage.getItem('session') || 'empty') + "
                    "':' + (sessionStorage.getItem('session') || 'empty');</script>";
            if (path.starts_with("/privacy/opfs/"))
                body = R"HTML(<script>
async function probe() {
    const root = await navigator.storage.getDirectory();
    const value = location.pathname.split("/").pop();
    const handle = await root.getFileHandle("owner", {create: value !== "read"});
    if (value !== "read") {
        const writer = await handle.createWritable();
        await writer.write(value);
        await writer.close();
    }
    const file = await handle.getFile();
    return file.name + ":" + file.size + ":" + await file.text();
}
probe().then(t => document.title = t, e => document.title = e.name);
</script>)HTML";
            if (path.starts_with("/privacy/cache-storage/"))
                body = R"HTML(<script>
async function probe() {
    const cache = await caches.open("probe");
    const previous = await cache.match("/entry");
    if (previous) return "unexpected:" + await previous.text();
    await cache.put("/entry", new Response(location.pathname.split("/").pop()));
    return "stored:" + await (await cache.match("/entry")).text();
}
probe().then(t => document.title = t, e => document.title = e.name);
</script>)HTML";
            if (path == "/privacy/token")
                body = received;
            if (path == "/privacy/network-worker")
                body = R"HTML(<script>
const worker = new Worker("/privacy/network-worker.js");
worker.onmessage = e => document.title = "network:" + e.data;
</script>)HTML";
            if (path == "/privacy/auth-token" || path == "/privacy/challenge") {
                if (headers.find("\r\nauthorization:") == std::string::npos) {
                    if (path == "/privacy/challenge")
                        response = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"fixture\"\r\n"
                                   "Cache-Control: no-store\r\nConnection: close\r\n";
                    body = "anonymous";
                } else {
                    body = request.find("Basic YTph") != std::string::npos ? "alpha" : "unexpected";
                }
            }
            if (path == "/privacy/auth" || path == "/privacy/auth-challenge")
                body = R"HTML(<script>
const headers = location.hash === "#explicit" ? {Authorization:"Basic YTph"} : {};
fetch(location.pathname.endsWith("-challenge") ? "/privacy/challenge" : "/privacy/auth-token", {headers})
    .then(async r=>r.status+":"+await r.text())
    .then(t=>document.title="auth:"+t, e=>document.title="auth:"+e.name);
</script>)HTML";
            if (path == "/privacy/connection")
                body = R"HTML(<script>
async function probe() {
    const first = await (await fetch("/connection")).text();
    const second = await (await fetch("/connection")).text();
    document.title = "socket:" + first + ":" + second;
}
probe();
</script>)HTML";
            if (path == "/privacy/popup")
                body = R"HTML(<title>Open popup</title>
<button style="position:fixed;inset:0;width:100%;height:100%" onclick="window.open('/privacy/read')">Open</button>)HTML";
            if (path == "/privacy/dialog")
                body = R"HTML(<script>document.title = confirm("Continue?") ? "accepted" : "declined";</script>)HTML";
            if (path == "/privacy/permission" || path == "/privacy/permission-again")
                body = R"HTML(<script>
navigator.geolocation.getCurrentPosition(() => document.title="allowed",
    error => document.title="error:" + error.code);
</script>)HTML";
            if (path == "/privacy/worker")
                body = R"HTML(<script>
const worker = new SharedWorker("/worker.js");
worker.port.onmessage = e => document.title = "worker:" + e.data;
</script>)HTML";
            if (path == "/privacy/cache")
                body = R"HTML(<script>
fetch("/cache-token").then(r => r.text()).then(t => document.title = "cache:" + t);
</script>)HTML";
            if (path == "/privacy/blob")
                body = R"HTML(<script>
if (!location.hash) document.title = URL.createObjectURL(new Blob(["mine"]));
else fetch(location.hash.slice(1)).then(r => r.text()).then(t => document.title = t,
    () => document.title = "blocked");
</script>)HTML";
            if (path.starts_with("/privacy/channel/")) {
                body = R"HTML(<!doctype html><script>
const channel = new BroadcastChannel("isolation");
const role = location.pathname.split("/").pop();
if (role === "listen") {
    const seen = new Set();
    channel.onmessage = event => {
        seen.add(event.data);
        document.title = Array.from(seen).sort().join(",");
    };
    document.title = "listening";
} else {
    channel.postMessage(role);
    document.title = "sent";
}
</script>)HTML";
            }
            if (path.starts_with("/privacy/idb/")) {
                body = R"HTML(<!doctype html><script>
const request = indexedDB.open("identity", 1);
request.onupgradeneeded = () => request.result.createObjectStore("probe");
request.onerror = () => document.title = "open failed";
request.onsuccess = () => {
    const db = request.result;
    const tx = db.transaction("probe", "readwrite");
    const store = tx.objectStore("probe");
    const previous = store.get("owner");
    const value = location.pathname.split("/").pop();
    if (value === "busy") {
        const write = () => store.put("pending", "owner").onsuccess = () => {
            document.title = "writing";
            write();
        };
        write();
        return;
    }
    if (value !== "read") store.put(value, "owner");
    tx.onabort = () => document.title = "transaction aborted";
    tx.oncomplete = () => {
        db.close();
        document.title = "owner:" + (previous.result ?? "empty");
    };
};
</script>)HTML";
            }
            response += "Content-Length: " + std::to_string(body.size()) + "\r\n\r\n" + body;
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }

        if (path == "/missing") {
            auto response = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
            (void)send_all(socket, response, strlen(response));
            close(socket);
            return;
        }

        if (path == "/link-page" || path == "/blob-page") {
            std::string body = "<!doctype html><title>Download Link</title><a href=\"/link-file\" "
                               "download=\"link-suggested.txt\" style=\"font-size:24px\">Download fixture</a>";
            if (path == "/blob-page")
                body = R"HTML(<!doctype html><a id="save" download="viewer.pdf" style="font-size:24px">Save</a>
                    <script>
                    const link = document.getElementById('save');
                    link.href = URL.createObjectURL(new Blob(['%PDF-1.7\nfixture'], {type:'application/pdf'}));
                    document.title = 'Blob ready';
                    </script>)HTML";
            auto header = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: " +
                          std::to_string(body.size()) + "\r\n\r\n";
            (void)send_all(socket, header.data(), header.size());
            (void)send_all(socket, body.data(), body.size());
            close(socket);
            return;
        }

        if (path == "/inline-pdf") {
            constexpr std::string_view body = "%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n"
                                              "2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n"
                                              "3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\n"
                                              "trailer<</Root 1 0 R>>\n%%EOF\n";
            auto response = "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nConnection: close\r\n"
                            "Content-Disposition: inline; filename=\"Invoice March.pdf\"\r\nContent-Length: " +
                            std::to_string(body.size()) + "\r\n\r\n" + std::string(body);
            (void)send_all(socket, response.data(), response.size());
            close(socket);
            return;
        }

        if (path == "/resumable") {
            serve_ranged(socket, request);
            return;
        }

        auto const is_unknown = path == "/unknown";
        auto const is_slow = path == "/slow" || path == "/slow-attachment";
        if (path == "/session-attachment")
            m_session_download = true;
        auto const is_attachment = path == "/session-attachment" || path == "/attachment" || path == "/slow-attachment";
        auto const size = is_slow ? 24U * 1024U * 1024U : path == "/large" ? 3U * 1024U * 1024U : 64U * 1024U;
        std::string headers = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n";
        if (!is_unknown)
            headers += "Content-Length: " + std::to_string(size) + "\r\n";
        if (is_attachment)
            headers += "Content-Disposition: attachment; filename=\"page-suggested.txt\"\r\n";
        headers += "\r\n";
        if (!send_all(socket, headers.data(), headers.size())) {
            close(socket);
            return;
        }

        std::string chunk(16U * 1024U, 'x');
        auto remaining = size;
        while (remaining > 0) {
            auto count = std::min(remaining, static_cast<unsigned>(chunk.size()));
            if (!send_all(socket, chunk.data(), count))
                break;
            remaining -= count;
            if (is_slow || path == "/large")
                std::this_thread::sleep_for(1ms);
        }
        shutdown(socket, SHUT_RDWR);
        close(socket);
    }

    // A slow file that honours one `Range: bytes=a-b` request, so a download can pause and resume.
    static void serve_ranged(int socket, std::string const& request) {
        constexpr uint64_t size = 8U * 1024U * 1024U;
        uint64_t first = 0;
        uint64_t last = size - 1;
        auto headers = request.substr(0, request.find("\r\n\r\n"));
        std::transform(headers.begin(), headers.end(), headers.begin(),
                       [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
        constexpr std::string_view range_prefix = "\r\nrange: bytes=";
        auto range = headers.find(range_prefix);
        if (range != std::string::npos) {
            auto start = range + range_prefix.size();
            auto spec = headers.substr(start, headers.find("\r\n", start) - start);
            auto dash = spec.find('-');
            first = std::stoull(spec.substr(0, dash));
            if (dash + 1 < spec.size())
                last = std::min<uint64_t>(std::stoull(spec.substr(dash + 1)), size - 1);
        }
        std::string response = range == std::string::npos ? "HTTP/1.1 200 OK\r\n" : "HTTP/1.1 206 Partial Content\r\n";
        response += "Content-Disposition: attachment; filename=resume.bin\r\nConnection: close\r\nContent-Type: "
                    "application/octet-stream\r\nAccept-Ranges: bytes\r\n"
                    "ETag: \"resumable-v1\"\r\nCache-Control: no-store\r\n";
        response += "Content-Length: " + std::to_string(last - first + 1) + "\r\n";
        if (range != std::string::npos)
            response += "Content-Range: bytes " + std::to_string(first) + "-" + std::to_string(last) + "/" +
                        std::to_string(size) + "\r\n";
        response += "\r\n";
        if (send_all(socket, response.data(), response.size())) {
            std::string chunk(16U * 1024U, 'r');
            for (auto remaining = last - first + 1; remaining > 0;) {
                auto count = std::min<uint64_t>(remaining, chunk.size());
                if (!send_all(socket, chunk.data(), count))
                    break;
                remaining -= count;
                std::this_thread::sleep_for(1ms);
            }
        }
        shutdown(socket, SHUT_RDWR);
        close(socket);
    }

    int m_listener{-1};
    std::atomic<bool> m_stopping{};
    std::atomic<bool> m_session_download{};
    std::atomic<bool> m_crossed_connection{};
    std::string m_base_url;
    std::thread m_accept_thread;
    std::mutex m_workers_lock;
    std::vector<std::thread> m_workers;
    std::string m_error;
    bool m_valid{};
};
