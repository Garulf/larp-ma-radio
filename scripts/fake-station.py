#!/usr/bin/env python3
"""Serves an MP3 file over and over as a radio station, the way Web Broadcast does.

Usage: fake-station.py <file.mp3> <port> [bytes per second]
A station with "long" in its address sends a very long title.
"""

import socketserver
import sys
import time

TITLE_INTERVAL = 16384
BURST_SECONDS = 2
TITLE = "Test - Tone"
LONG_TITLE = "Several Artists & Their Friends - A Song With A Very Long Name (feat. Somebody Else, YS & J3) (Official Video)"


def title_block(title):
    text = f"StreamTitle='{title}';".encode()
    blocks = -(-len(text) // 16)
    return bytes([blocks]) + text.ljust(blocks * 16, b"\0")


class Station(socketserver.StreamRequestHandler):
    def handle(self):
        request = self.rfile.readline()
        while self.rfile.readline().strip():
            pass
        print(time.strftime("%T"), "listener came", flush=True)
        head = f"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\nicy-metaint: {TITLE_INTERVAL}\r\n\r\n"
        title = title_block(LONG_TITLE if b"long" in request else TITLE)
        start, sent = time.monotonic(), 0
        try:
            self.wfile.write(head.encode())
            while True:
                at = sent % len(self.server.audio)
                chunk = (self.server.audio[at:] + self.server.audio * 2)[:TITLE_INTERVAL]
                self.wfile.write(chunk + (b"\0" if sent else title))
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
