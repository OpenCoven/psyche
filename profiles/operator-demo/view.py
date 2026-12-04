#!/usr/bin/env python3
"""Serve one redacted operator replay and its viewer on localhost."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path

from replay import MAX_BYTES, SCHEMA

HERE = Path(__file__).resolve().parent
SITE = HERE.parents[1] / "site/assets"
STATIC = {
    "/": (HERE / "web/index.html", "text/html"),
    "/presenter.css": (HERE / "web/presenter.css", "text/css"),
    "/presenter.js": (HERE / "web/presenter.js", "text/javascript"),
    "/style.css": (SITE / "style.css", "text/css"),
    "/logo.svg": (SITE / "opencoven-logo.svg", "image/svg+xml"),
}
for font in ("inter-normal-latin", "eb-garamond-normal-latin", "jetbrains-mono-normal-latin"):
    STATIC[f"/fonts/{font}.woff2"] = (SITE / f"fonts/{font}.woff2", "font/woff2")


def read_record(path):
    with path.open("rb") as recording:
        data = recording.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise ValueError("Recording exceeds 64 KiB")
    record = json.loads(data)
    if not isinstance(record, dict) or record.get("schema") != SCHEMA:
        raise ValueError("Expected a Psyche operator recording")
    return record


def serve(path, port, follow):
    if not follow:
        read_record(path)

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}":
                self.send_error(403)
                return
            if self.path == "/recording.json":
                try:
                    record = read_record(path)
                except (OSError, ValueError):
                    if not follow:
                        self.send_error(422, "Recording unavailable")
                        return
                    record = None
                data = json.dumps({"follow": follow, "record": record}).encode()
                content_type = "application/json"
            elif self.path in STATIC:
                source, content_type = STATIC[self.path]
                data = source.read_bytes()
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Content-Security-Policy",
                             "default-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'")
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", port), Handler) as server:
        print(f"http://127.0.0.1:{server.server_port}/", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recording", type=Path, help="redacted file created by run.py --export")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--follow", action="store_true", help="watch the file during a stepped run")
    args = parser.parse_args()
    try:
        serve(args.recording.absolute(), args.port, args.follow)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Presenter could not open the recording: {error}\n")
