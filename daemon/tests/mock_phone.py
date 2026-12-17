#!/usr/bin/env python3
"""Stdlib-only TLS WebSocket mock phone for Sawt+ Rust R1 integration tests.

Modes:
  tls_only    TLS handshake only (accepts sequential connections)
  verify      TLS + WebSocket upgrade, then waits briefly and closes
  ready       hello -> ready -> frames, ping/pong/stats mid-stream
  pair_ok     pair -> paired
  pair_reject pair -> error

No external packages; used only from tests for isolated localhost checks.
"""
import argparse
import base64
import hashlib
import json
import os
import socket
import ssl
import sys
import time

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def parse_args():
    p = argparse.ArgumentParser()
    p.add_argument("--cert", required=True)
    p.add_argument("--key", required=True)
    p.add_argument("--port-file", required=True)
    p.add_argument("--port", type=int, default=0)
    p.add_argument("--events", required=True)
    p.add_argument("--mode", default="ready")
    p.add_argument("--frames", type=int, default=12)
    p.add_argument("--frame-interval-ms", type=float, default=2.0)
    p.add_argument("--expected-token", default="")
    p.add_argument("--expected-code", default="123456")
    p.add_argument("--name", default="Fake Phone")
    p.add_argument("--id", default="dev-1")
    p.add_argument("--token", default="tok-from-phone")
    p.add_argument("--advertised-fp", default="")
    p.add_argument("--omit-advertised", action="store_true")
    p.add_argument("--min-tls", default="")
    p.add_argument("--max-tls", default="")
    p.add_argument("--retry-after", type=int, default=0)
    p.add_argument("--start-delay-ms", type=float, default=0.0)
    return p.parse_args()


ARGS = parse_args()
EVENTS_LOCK = None


def emit(event, **fields):
    rec = {"event": event}
    rec.update(fields)
    with open(ARGS.events, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec, separators=(",", ":")) + "\n")
        f.flush()


def cert_fingerprint():
    with open(ARGS.cert, "r", encoding="utf-8") as f:
        pem = f.read()
    der = ssl.PEM_cert_to_DER_cert(pem)
    return hashlib.sha256(der).hexdigest()


class WS:
    def __init__(self, conn, leftover=b""):
        self.conn = conn
        self.buf = bytearray(leftover)

    def _read_exact(self, n):
        while len(self.buf) < n:
            chunk = self.conn.recv(max(4096, n - len(self.buf)))
            if not chunk:
                raise ConnectionError("eof")
            self.buf.extend(chunk)
        out = bytes(self.buf[:n])
        del self.buf[:n]
        return out

    def read_frame(self):
        b0, b1 = self._read_exact(2)
        fin = (b0 & 0x80) != 0
        opcode = b0 & 0x0F
        masked = (b1 & 0x80) != 0
        ln = b1 & 0x7F
        if ln == 126:
            ln = int.from_bytes(self._read_exact(2), "big")
        elif ln == 127:
            ln = int.from_bytes(self._read_exact(8), "big")
        if ln > 4 * 1024 * 1024:
            raise ValueError("frame too large")
        mask = self._read_exact(4) if masked else b""
        payload = bytearray(self._read_exact(ln))
        if masked:
            for i in range(len(payload)):
                payload[i] ^= mask[i % 4]
        return fin, opcode, bytes(payload)

    def send_frame(self, opcode, payload=b"", fin=True, masked=False):
        head = bytearray([(0x80 if fin else 0) | opcode])
        ln = len(payload)
        mask_bit = 0x80 if masked else 0
        if ln <= 125:
            head.append(mask_bit | ln)
        elif ln <= 0xFFFF:
            head.append(mask_bit | 126)
            head.extend(ln.to_bytes(2, "big"))
        else:
            head.append(mask_bit | 127)
            head.extend(ln.to_bytes(8, "big"))
        if masked:
            mask = os.urandom(4)
            head.extend(mask)
            payload = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.conn.sendall(bytes(head) + payload)

    def send_json(self, obj, masked=False):
        self.send_frame(
            1, json.dumps(obj, separators=(",", ":")).encode("utf-8"), masked=masked
        )

    def send_pcm(self, data):
        self.send_frame(2, data)

    def read_message(self):
        fragments = None
        frag_op = None
        while True:
            fin, opcode, payload = self.read_frame()
            if opcode == 0x8:
                if len(payload) >= 2:
                    self.send_frame(0x8, payload[:2])
                else:
                    self.send_frame(0x8)
                return None
            if opcode == 0x9:
                self.send_frame(0xA, payload)
                continue
            if opcode == 0xA:
                continue
            if opcode == 0x1 or opcode == 0x2:
                if fin:
                    return (opcode, payload)
                fragments = bytearray(payload)
                frag_op = opcode
            elif opcode == 0x0:
                if fragments is None:
                    raise ValueError("unexpected continuation")
                fragments.extend(payload)
                if fin:
                    return (frag_op, bytes(fragments))
                continue
            else:
                raise ValueError("unknown opcode")


def ws_handshake(conn, leftover=b""):
    data = bytearray(leftover)
    while b"\r\n\r\n" not in data:
        chunk = conn.recv(4096)
        if not chunk:
            return None
        data.extend(chunk)
        if len(data) > 64 * 1024:
            raise ValueError("handshake too large")
    head, _, rest = bytes(data).partition(b"\r\n\r\n")
    lines = head.decode("latin1").split("\r\n")
    headers = {}
    for line in lines[1:]:
        if ":" in line:
            k, v = line.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    key = headers.get("sec-websocket-key", "")
    accept = base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()
    resp = (
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
    )
    conn.sendall(resp.encode("latin1"))
    return WS(conn, rest)


def advertised_fp(actual):
    if ARGS.omit_advertised:
        return None
    if ARGS.advertised_fp:
        return ARGS.advertised_fp
    return actual


def pcm_frames(count, phase):
    """Yields 1920-byte 48 kHz mono s16le 440 Hz frames; returns updated phase."""
    import math
    step = 2.0 * math.pi * 440.0 / 48000.0
    for _ in range(count):
        vals = []
        for _ in range(960):
            vals.append(int(math.sin(phase) * 0.2 * 32767))
            phase += step
            if phase > 2.0 * math.pi:
                phase -= 2.0 * math.pi
        yield __import__("struct").pack("<960h", *vals)
    return phase


def make_tls_context():
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(ARGS.cert, ARGS.key)
    if ARGS.min_tls == "1.2":
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
    elif ARGS.min_tls == "1.3":
        ctx.minimum_version = ssl.TLSVersion.TLSv1_3
    if ARGS.max_tls == "1.2":
        ctx.maximum_version = ssl.TLSVersion.TLSv1_2
    elif ARGS.max_tls == "1.3":
        ctx.maximum_version = ssl.TLSVersion.TLSv1_3
    return ctx


def handle_ready(raw):
    ws = ws_handshake(raw)
    if ws is None:
        return
    actual = cert_fingerprint()
    while True:
        msg = ws.read_message()
        if msg is None:
            return
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") != "hello":
            continue
        token = obj.get("token", "")
        emit(
            "hello",
            client=obj.get("client", ""),
            token_len=len(token),
            token_ok=(token == ARGS.expected_token),
        )
        ready = {
            "type": "ready",
            "version": 1,
            "id": ARGS.id,
            "name": ARGS.name,
            "rate": 48000,
            "channels": 1,
            "format": "s16le",
            "frame_ms": 20,
            "clients": 1,
        }
        fp = advertised_fp(actual)
        if fp is not None:
            ready["cert_sha256"] = fp
        ws.send_json(ready)
        break

    phase = 0.0
    pre = max(0, ARGS.frames // 2) if ARGS.frames > 0 else 0
    post = max(0, ARGS.frames - pre)
    if pre > 0:
        import math
        step = 2.0 * math.pi * 440.0 / 48000.0
        for _ in range(pre):
            vals = []
            for _ in range(960):
                vals.append(int(math.sin(phase) * 0.2 * 32767))
                phase += step
                if phase > 2.0 * math.pi:
                    phase -= 2.0 * math.pi
            ws.send_pcm(__import__("struct").pack("<960h", *vals))
            if ARGS.frame_interval_ms > 0:
                time.sleep(ARGS.frame_interval_ms / 1000.0)
        emit("pre_frames_sent", count=pre)

    if post > 0:
        # Wait for the daemon's 2 s text ping during the quiet period.
        got_ping = False
        deadline = time.time() + 5.0
        while time.time() < deadline:
            try:
                ws.conn.settimeout(max(0.05, deadline - time.time()))
                msg = ws.read_message()
            except Exception:
                return
            if msg is None:
                return
            opcode, payload = msg
            if opcode != 1:
                continue
            try:
                obj = json.loads(payload.decode("utf-8"))
            except Exception:
                continue
            if obj.get("type") == "pong":
                emit("client_pong", t=obj.get("t", 0))
                continue
            if obj.get("type") != "ping":
                continue
            t = obj.get("t", 0)
            emit("ping", t=t)
            ws.send_json({"type": "pong", "t": t})
            emit("pong_sent", t=t)
            ws.send_json(
                {"type": "stats", "version": 1, "clients": 2, "rtt_ms": 7}
            )
            emit("stats_sent")
            got_ping = True
            break
        if not got_ping:
            emit("ping_timeout")
        import math
        step = 2.0 * math.pi * 440.0 / 48000.0
        for _ in range(post):
            vals = []
            for _ in range(960):
                vals.append(int(math.sin(phase) * 0.2 * 32767))
                phase += step
                if phase > 2.0 * math.pi:
                    phase -= 2.0 * math.pi
            ws.send_pcm(__import__("struct").pack("<960h", *vals))
            if ARGS.frame_interval_ms > 0:
                time.sleep(ARGS.frame_interval_ms / 1000.0)
        emit("frames_sent", count=ARGS.frames)

    # Keep serving pings until the client closes.
    ws.conn.settimeout(1.0)
    while True:
        try:
            msg = ws.read_message()
        except socket.timeout:
            continue
        except Exception:
            return
        if msg is None:
            return
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") == "ping":
            t = obj.get("t", 0)
            emit("ping", t=t)
            ws.send_json({"type": "pong", "t": t})



def handle_stream(raw):
    """Continuous 440 Hz 1920-byte frames at 50 fps until closed."""
    import math
    import struct

    ws = ws_handshake(raw)
    if ws is None:
        return
    actual = cert_fingerprint()
    while True:
        msg = ws.read_message()
        if msg is None:
            return
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") != "hello":
            continue
        token = obj.get("token", "")
        emit(
            "hello",
            client=obj.get("client", ""),
            token_len=len(token),
            token_ok=(token == ARGS.expected_token),
        )
        ready = {
            "type": "ready",
            "version": 1,
            "id": ARGS.id,
            "name": ARGS.name,
            "rate": 48000,
            "channels": 1,
            "format": "s16le",
            "frame_ms": 20,
            "clients": 1,
        }
        fp = advertised_fp(actual)
        if fp is not None:
            ready["cert_sha256"] = fp
        ws.send_json(ready)
        break
    if ARGS.start_delay_ms > 0:
        time.sleep(ARGS.start_delay_ms / 1000.0)
    emit("stream_started")
    step = 2.0 * math.pi * 440.0 / 48000.0
    phase = 0.0
    count = 0
    try:
        while True:
            vals = []
            for _ in range(960):
                vals.append(int(math.sin(phase) * 0.2 * 32767))
                phase += step
                if phase > 2.0 * math.pi:
                    phase -= 2.0 * math.pi
            ws.send_pcm(struct.pack("<960h", *vals))
            count += 1
            if count % 500 == 0:
                emit("stream_progress", frames=count)
            time.sleep(0.02)
    except Exception as exc:
        emit("stream_ended", frames=count, error=type(exc).__name__)
        return

def handle_pair(raw, ok):
    ws = ws_handshake(raw)
    if ws is None:
        return
    deadline = time.time() + 10.0
    while time.time() < deadline:
        ws.conn.settimeout(max(0.05, deadline - time.time()))
        try:
            msg = ws.read_message()
        except Exception:
            return
        if msg is None:
            return
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") != "pair":
            continue
        emit(
            "pair",
            code_ok=(obj.get("code", "") == ARGS.expected_code),
            client=obj.get("client", ""),
        )
        if ok:
            reply = {
                "type": "paired",
                "version": 1,
                "token": ARGS.token,
                "id": ARGS.id,
                "name": ARGS.name,
            }
            fp = advertised_fp(cert_fingerprint())
            if fp is not None:
                reply["cert_sha256"] = fp
            ws.send_json(reply)
            emit("paired_sent")
        else:
            ws.send_json(
                {
                    "type": "error",
                    "error": "invalid code",
                    "retry_after": ARGS.retry_after,
                }
            )
            emit("error_sent")
        time.sleep(0.2)
        return


def handle_verify(raw):
    ws = ws_handshake(raw)
    if ws is None:
        emit("verify_handshake_failed")
        return
    emit("verified")
    try:
        ws.conn.settimeout(1.0)
        ws.read_message()
    except Exception:
        pass


def hello_ready(ws):
    while True:
        msg = ws.read_message()
        if msg is None:
            return False
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") != "hello":
            continue
        token = obj.get("token", "")
        emit(
            "hello",
            client=obj.get("client", ""),
            token_len=len(token),
            token_ok=(token == ARGS.expected_token),
        )
        ready = {
            "type": "ready",
            "version": 1,
            "id": ARGS.id,
            "name": ARGS.name,
            "rate": 48000,
            "channels": 1,
            "format": "s16le",
            "frame_ms": 20,
            "clients": 1,
        }
        fp = advertised_fp(cert_fingerprint())
        if fp is not None:
            ready["cert_sha256"] = fp
        ws.send_json(ready)
        return True


def handle_slow_upgrade(raw):
    raw.settimeout(5.0)
    try:
        raw.recv(4096)
    except Exception:
        pass
    emit("slow_upgrade_request")
    try:
        time.sleep(3.0)
    except Exception:
        pass
    try:
        raw.recv(1)
    except Exception:
        pass
    emit("slow_upgrade_done")


def handle_pair_required(raw):
    ws = ws_handshake(raw)
    if ws is None:
        return
    while True:
        msg = ws.read_message()
        if msg is None:
            return
        opcode, payload = msg
        if opcode != 1:
            continue
        try:
            obj = json.loads(payload.decode("utf-8"))
        except Exception:
            continue
        if obj.get("type") != "hello":
            continue
        token = obj.get("token", "")
        emit(
            "hello",
            client=obj.get("client", ""),
            token_len=len(token),
            token_ok=(token == ARGS.expected_token),
        )
        break
    reply = {"type": "pair_required", "version": 1}
    fp = advertised_fp(cert_fingerprint())
    if fp is not None:
        reply["cert_sha256"] = fp
    ws.send_json(reply)
    emit("pair_required_sent")
    time.sleep(0.2)


def handle_ws_fragmented(raw):
    ws = ws_handshake(raw)
    if ws is None:
        return
    if not hello_ready(ws):
        return
    payload = bytes((i * 7 + 3) % 251 for i in range(1920))
    ws.send_frame(2, payload[:960], fin=False)
    ws.send_frame(0, payload[960:], fin=True)
    emit("fragmented_sent", bytes=1920)
    ws.send_json(
        {"type": "stats", "version": 1, "clients": 3, "rtt_ms": 4}, masked=True
    )
    emit("masked_stats_sent")
    time.sleep(0.5)


def handle_ws_oversize(raw):
    ws = ws_handshake(raw)
    if ws is None:
        return
    if not hello_ready(ws):
        return
    try:
        ws.send_frame(2, b"x" * 8000)
    except Exception:
        pass
    emit("oversize_sent")
    time.sleep(0.3)


def main():
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", ARGS.port))
    srv.listen(16)
    port = srv.getsockname()[1]
    tmp = ARGS.port_file + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(str(port))
    os.replace(tmp, ARGS.port_file)
    ctx = make_tls_context()
    first_pair_conn = True
    while True:
        try:
            conn, _ = srv.accept()
        except Exception:
            continue
        try:
            raw = ctx.wrap_socket(conn, server_side=True)
            raw.settimeout(15.0)
            if ARGS.mode == "tls_only":
                emit("tls_ok")
                time.sleep(0.05)
                raw.close()
            elif ARGS.mode == "verify":
                handle_verify(raw)
                raw.close()
            elif ARGS.mode == "ready":
                handle_ready(raw)
                raw.close()
            elif ARGS.mode == "stream":
                handle_stream(raw)
                raw.close()
            elif ARGS.mode == "pair_ok":
                handle_pair(raw, True)
                raw.close()
            elif ARGS.mode == "pair_then_stream":
                if first_pair_conn:
                    first_pair_conn = False
                    handle_pair(raw, True)
                else:
                    handle_stream(raw)
                raw.close()
            elif ARGS.mode == "pair_reject":
                handle_pair(raw, False)
                raw.close()
            elif ARGS.mode == "slow_upgrade":
                handle_slow_upgrade(raw)
                raw.close()
            elif ARGS.mode == "pair_required":
                handle_pair_required(raw)
                raw.close()
            elif ARGS.mode == "ws_fragmented":
                handle_ws_fragmented(raw)
                raw.close()
            elif ARGS.mode == "ws_oversize":
                handle_ws_oversize(raw)
                raw.close()
            else:
                emit("unknown_mode")
                raw.close()
        except Exception as exc:
            emit("conn_error", error=type(exc).__name__)
            try:
                conn.close()
            except Exception:
                pass


if __name__ == "__main__":
    main()
