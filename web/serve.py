"""Serve the website on this computer, the game at /play: web/serve.py [PORT]
(8000).
Sends the headers that let its threads share memory."""
import functools, http.server, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
SOUNDS = os.path.join(HERE, "../crates/client/sounds")

class Handler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
        # Always the latest build.
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def translate_path(self, path):
        # As the hub has it: pages go without their .html.
        if path.startswith("/sounds/"):
            return os.path.join(SOUNDS, os.path.basename(path))
        path = super().translate_path(path)
        return path + ".html" if os.path.exists(path + ".html") else path

    def log_message(self, *args):
        pass

class Server(http.server.ThreadingHTTPServer):
    # A page asks for more at once than the usual 5 waiting: macOS turns the
    # rest away.
    request_queue_size = 128

port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
handler = functools.partial(Handler, directory=HERE)
with Server(("127.0.0.1", port), handler) as server:
    print(f"http://localhost:{port}/play")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
