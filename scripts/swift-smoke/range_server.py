#!/usr/bin/env python3
"""Server HTTP kecil dengan dukungan Range untuk smoke test jembatan Swift.

Pakai: range_server.py UKURAN_BYTE FILE_INFO [JEDA_MS_PER_32KIB]
JEDA_MS_PER_32KIB memperlambat pengiriman (untuk melihat progress di UI); default 0.
Menulis "PORT SHA256" ke FILE_INFO begitu siap, lalu melayani /file.bin sampai dimatikan.
"""
import hashlib
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

size = int(sys.argv[1])
delay = (float(sys.argv[3]) / 1000.0) if len(sys.argv) > 3 else 0.0
body = bytes(((i * 7) + (i // 251)) % 256 for i in range(size))
etag = '"smoke-v1"'


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):  # tanpa log ke stderr
        pass

    def do_GET(self):
        if self.path in ("/", "/index.html"):
            page = (b"<!doctype html><title>OpenDownloader test</title><h1>OpenDownloader test page</h1>"
                    b'<p><a id="zip" href="/test.zip">Download test.zip</a></p>')
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(page)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(page)
            return
        if self.path not in ("/file.bin", "/test.zip"):
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        start, end, status = 0, size - 1, 200
        spec = self.headers.get("Range", "")
        if spec.startswith("bytes="):
            a, _, b = spec[6:].partition("-")
            start = int(a)
            end = min(int(b), size - 1) if b else size - 1
            status = 206
        chunk = body[start : end + 1]
        self.send_response(status)
        self.send_header("Content-Type", "application/zip" if self.path == "/test.zip" else "application/octet-stream")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("ETag", etag)
        if status == 206:
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.send_header("Content-Length", str(len(chunk)))
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            step = 32 * 1024
            for offset in range(0, len(chunk), step):
                self.wfile.write(chunk[offset : offset + step])
                if delay:
                    time.sleep(delay)
        except (BrokenPipeError, ConnectionResetError):
            pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
with open(sys.argv[2], "w") as f:
    f.write(f"{server.server_address[1]} {hashlib.sha256(body).hexdigest()}\n")
server.serve_forever()
