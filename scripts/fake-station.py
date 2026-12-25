#!/usr/bin/env python3
"""Serves an MP3 file over and over as a radio station, the way Web Broadcast does.

Usage: fake-station.py <file.mp3> <port> [bytes per second]
"""

import socketserver
import sys
import time

TITLE_INTERVAL = 16384
BURST_SECONDS = 2


class Station(socketserver.StreamRequestHandler):
    def handle(self):
        while self.rfile.readline().strip():
            pass
        print(time.strftime("%T"), "listener came", flush=True)
        head = f"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\nicy-metaint: {TITLE_INTERVAL}\r\n\r\n"
        title = b"StreamTitle='Test - Tone';".ljust(32, b"\0")
        start, sent = time.monotonic(), 0
        try:
            self.wfile.write(head.encode())
            while True:
                at = sent % len(self.server.audio)
                chunk = (self.server.audio[at:] + self.server.audio * 2)[:TITLE_INTERVAL]
                self.wfile.write(chunk + (b"\0" if sent else b"\x02" + title))
                sent += len(chunk)
                ahead = sent / self.server.rate - (time.monotonic() - start) - BURST_SECONDS
                time.sleep(max(0, ahead))
        except OSError:
            print(time.strftime("%T"), "listener left", flush=True)


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


with open(sys.argv[1], "rb") as file, Server(("127.0.0.1", int(sys.argv[2])), Station) as server:
    server.audio = file.read()
    server.rate = int(sys.argv[3]) if len(sys.argv) > 3 else 16000
    server.serve_forever()
