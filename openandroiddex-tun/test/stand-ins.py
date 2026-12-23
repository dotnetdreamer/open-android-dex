#!/usr/bin/env python3
"""The far ends of the engine's test (engine-on-linux.sh), on this container itself.

- A relay in the Internet tab's place on 127.0.0.1:47999. A request is one
  line to /tmp/heads.log, as the relay would read it. A request for
  blocked.example is refused the way the relay refuses a blocked website, one
  for slow.example is answered after 3 seconds, and every other one is taken
  and carried to the website below on the port asked for, whatever the name
- A website on 127.0.0.1:8081: GET /big is 40 MB whose SHA-256 is printed at
  the start, POST /up answers with the SHA-256 of what was sent, GET /hello
  is one short line
- A line echo on 127.0.0.1:8082, for a connection that says nothing for a while
"""
import hashlib
import http.server
import os
import socket
import socketserver
import threading
import time

BIG = os.urandom(1024 * 1024) * 40
print("BIG_SHA256", hashlib.sha256(BIG).hexdigest(), flush=True)


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        body = BIG if self.path == "/big" else b"hello from the website\n"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        left = int(self.headers.get("Content-Length", "0"))
        digest = hashlib.sha256()
        while left:
            piece = self.rfile.read(min(left, 65536))
            if not piece:
                break
            digest.update(piece)
            left -= len(piece)
        body = (digest.hexdigest() + "\n").encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class Threaded(socketserver.ThreadingMixIn, socketserver.TCPServer):
    allow_reuse_address = True
    daemon_threads = True
    request_queue_size = 512


class Echo(socketserver.StreamRequestHandler):
    def handle(self):
        for line in self.rfile:
            self.wfile.write(b"echo " + line)
            self.wfile.flush()


def pump(src, dst):
    try:
        while True:
            data = src.recv(65536)
            if not data:
                break
            dst.sendall(data)
    except OSError:
        pass
    try:
        dst.shutdown(socket.SHUT_WR)
    except OSError:
        pass


class Relay(socketserver.BaseRequestHandler):
    def handle(self):
        c = self.request
        head = b""
        while b"\r\n\r\n" not in head:
            data = c.recv(4096)
            if not data:
                return
            head += data
        head, rest = head.split(b"\r\n\r\n", 1)
        lines = head.decode("latin-1").split("\r\n")
        with open("/tmp/heads.log", "a") as log:
            log.write(" | ".join(lines) + "\n")
        target = lines[0].split(" ")[1]
        host, _, port = target.rpartition(":")
        if host == "blocked.example":
            c.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot here\n")
            return
        if host == "slow.example":
            time.sleep(3)
        try:
            up = socket.create_connection(("127.0.0.1", int(port)), timeout=5)
        except OSError:
            c.sendall(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            return
        up.settimeout(None)
        c.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
        if rest:
            up.sendall(rest)
        there = threading.Thread(target=pump, args=(c, up), daemon=True)
        there.start()
        pump(up, c)
        there.join()
        up.close()


for server in (Threaded(("127.0.0.1", 8081), Site), Threaded(("127.0.0.1", 8082), Echo), Threaded(("127.0.0.1", 47999), Relay)):
    threading.Thread(target=server.serve_forever, daemon=True).start()
print("STAND_INS_READY", flush=True)
while True:
    time.sleep(3600)
