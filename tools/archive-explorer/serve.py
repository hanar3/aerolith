"""Serve the archive explorer on a loopback address."""

import argparse
import json
import re
import subprocess
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from socketserver import TCPServer

ROOT = Path(__file__).resolve().parent
MAX_BODY = 640 * 1024
ASSETS = {
    "/": ("index.html", "text/html"),
    "/app.js": ("app.js", "text/javascript"),
    "/style.css": ("style.css", "text/css"),
}


class LoopbackServer(HTTPServer):
    def server_bind(self):
        TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address


class Explorer(BaseHTTPRequestHandler):
    timeout = 5

    def reply(self, status, mime, body):
        self.send_response(status)
        self.send_header("Content-Type", f"{mime}; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; object-src 'none'; frame-ancestors 'none'",
        )
        self.end_headers()
        self.wfile.write(body)

    def error(self, status, message):
        self.reply(status, "application/json", json.dumps({"error": message}).encode())

    def valid_host(self):
        if self.headers.get_all("Host") != [self.server.host]:
            self.error(403, "Open the exact loopback URL printed by the server.")
            return False
        return True

    def run_archive(self, action, argument, body=b""):
        command = [self.server.backend, str(self.server.directory), action, argument]
        if self.server.checksum:
            command.append(self.server.checksum)
        result = subprocess.run(
            command,
            input=body,
            capture_output=True,
            check=False,
        )
        if result.returncode:
            error = result.stderr.decode(errors="replace").strip()
            if "checksum configuration required for catalog" in error and not self.server.checksum:
                error = "This archive uses checksums. Restart the explorer with --checksum crc32 or --checksum crc32c to match the writer."
            self.error(500, error or "Archive operation failed.")
        else:
            self.reply(200, "application/json", result.stdout)

    def do_GET(self):
        if not self.valid_host():
            return
        if self.path in ASSETS:
            filename, mime = ASSETS[self.path]
            self.reply(200, mime, (ROOT / filename).read_bytes())
            return
        route = re.fullmatch(r"/api/(list|preview)/(\d{1,19})", self.path, flags=re.ASCII)
        if route and int(route[2]) <= 2**63 - 1:
            self.run_archive(route[1], route[2])
        else:
            self.error(404, "Page or recording route not found.")

    def do_POST(self):
        if not self.valid_host():
            return
        if self.headers.get("Origin") != f"http://{self.server.host}":
            self.error(403, "Entries must be submitted from the local explorer.")
            return
        route = re.fullmatch(r"/api/add/(-?\d{1,10})", self.path, flags=re.ASCII)
        if not route or not -(2**31) <= int(route[1]) < 2**31:
            self.error(400, "Enter a signed 32-bit stream ID.")
            return
        if self.headers.get_content_type() != "application/json":
            self.error(415, "Expected JSON entries.")
            return
        lengths = self.headers.get_all("Content-Length", [])
        if (
            len(lengths) != 1
            or not re.fullmatch(r"[0-9]{1,6}", lengths[0])
            or self.headers.get("Transfer-Encoding") is not None
        ):
            self.error(400, "Expected a single request length.")
            return
        size = int(lengths[0])
        if not 0 < size <= MAX_BODY:
            self.error(413, "Entry batch is too large or empty.")
            return
        body = self.rfile.read(size)
        if len(body) != size:
            self.error(400, "Incomplete entry batch.")
            return
        try:
            entries = json.loads(body)
            valid = isinstance(entries, list) and 1 <= len(entries) <= 100 and all(
                isinstance(entry, str) and 1 <= len(entry.encode()) <= 992
                for entry in entries
            )
        except (ValueError, RecursionError):
            valid = False
        if not valid:
            self.error(400, "Provide 1–100 entries of 1–992 UTF-8 bytes each.")
            return
        self.run_archive("add", route[1], body)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Stopped archive directory or a new path")
    parser.add_argument("--backend", type=Path, default=ROOT / "target/debug/archive-explorer")
    parser.add_argument("--checksum", choices=("crc32", "crc32c"), help="Match the archive writer's checksum algorithm")
    parser.add_argument("--port", type=int, default=8765)
    args = parser.parse_args()
    directory = args.directory.resolve()
    backend = args.backend.resolve()
    if not backend.is_file():
        parser.error("build the Rust backend first or supply --backend")
    if directory.exists() and (
        not directory.is_dir() or (not (directory / "archive.catalog").is_file() and any(directory.iterdir()))
    ):
        parser.error("choose an archive directory, an empty directory, or a new path")
    with LoopbackServer(("127.0.0.1", args.port), Explorer) as server:
        server.directory = directory
        server.checksum = args.checksum
        server.backend = str(backend)
        server.host = f"127.0.0.1:{server.server_port}"
        print(f"Archive Explorer at http://{server.host}/\nDirectory: {directory}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
