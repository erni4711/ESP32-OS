"""Z75: Fernbedienung am Board messen (nur Standardbibliothek + Pillow).

    python -I fern_pruefen.py <IP>[,<IP>] <Ordner fuer Bilder> [Wartezeit_s]

Board mit der Szene `fern` (presse_lauf.ps1: fester Schluessel, Programm
startet nach dem WLAN). Verbindet sich wie der Browser, minimiert das
Fenster, oeffnet und schliesst das Startmenue und misst Bilder, Bytes und
die Zeit vom Klick bis zum ersten geaenderten Bild. Aendert keine Daten auf
dem Geraet.
"""
import base64
import os
import socket
import struct
import sys
import time

from PIL import Image

PORT, SCHLUESSEL = 8081, "esp32test"


class Fern:
    def __init__(self, ips, warten):
        ende, self.s = time.time() + warten, None
        while self.s is None:
            for ip in ips:
                try:
                    self.s = socket.create_connection((ip, PORT), 3)
                    break
                except OSError:
                    if time.time() > ende:
                        raise
            else:
                time.sleep(2)
        self.s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        k = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(f"GET /{SCHLUESSEL}/ws HTTP/1.1\r\nHost: {ip}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {k}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        self.puffer = b""
        while b"\r\n\r\n" not in self.puffer:
            self.puffer += self.s.recv(4096)
        kopf, self.puffer = self.puffer.split(b"\r\n\r\n", 1)
        assert b" 101 " in kopf.split(b"\r\n")[0], kopf
        g = self.rahmen(10)
        self.w, self.h = struct.unpack("<HH", g[1:5])
        self.bild = [0] * (self.w * self.h)

    def holen(self, n, frist):
        while len(self.puffer) < n:
            self.s.settimeout(max(0.01, frist - time.time()))
            d = self.s.recv(65536)
            if not d:
                raise ConnectionError("getrennt")
            self.puffer += d
        d, self.puffer = self.puffer[:n], self.puffer[n:]
        return d

    def rahmen(self, sekunden):
        """Naechster Rahmen oder None (nichts gekommen)."""
        frist = time.time() + sekunden
        if len(self.puffer) < 2:
            try:
                self.s.settimeout(max(0.01, sekunden))
                d = self.s.recv(65536)
                if not d:
                    raise ConnectionError("getrennt")
                self.puffer += d
            except (TimeoutError, socket.timeout):
                return None
        frist = max(frist, time.time() + 10)
        k = self.holen(2, frist)
        n = k[1]
        if n == 126:
            n = struct.unpack(">H", self.holen(2, frist))[0]
        elif n == 127:
            n = struct.unpack(">Q", self.holen(8, frist))[0]
        return self.holen(n, frist)

    def sende(self, m):
        b, k = m.encode(), os.urandom(4)
        self.s.sendall(bytes([0x81, 0x80 | len(b)]) + k + bytes(x ^ k[i % 4] for i, x in enumerate(b)))

    def zeichnen(self, d):
        i, w = 1, self.w
        while i < len(d):
            x, y, b, h = struct.unpack_from("<4H", d, i)
            i += 8
            p, n = [], b * h
            while len(p) < n:
                o = d[i]
                i += 1
                if o >> 6 == 3:
                    art, l = o >> 5 & 1, ((o & 31) << 8 | d[i]) + 1
                    i += 1
                else:
                    art, l = o >> 6, (o & 63) + 1
                if art == 0:
                    p += [p[-1] if p else 0] * l
                elif art == 1:
                    for _ in range(l):
                        p.append(p[-b])
                else:
                    p += struct.unpack_from(f"<{l}H", d, i)
                    i += 2 * l
            for z in range(h):
                a = (y + z) * w + x
                self.bild[a:a + b] = p[z * b:(z + 1) * b]

    def laufen(self, sekunden, bis_ruhe=None):
        """Bilder annehmen; liefert (Bilder, Bytes, Zeit bis zum ersten)."""
        t0, erstes, n, byte, zuletzt = time.time(), None, 0, 0, time.time()
        while time.time() - t0 < sekunden:
            if bis_ruhe and n and time.time() - zuletzt > bis_ruhe:
                break
            d = self.rahmen(min(0.05, sekunden))
            if d is None:
                continue
            erstes = erstes or time.time() - t0
            zuletzt = time.time()
            n, byte = n + 1, byte + len(d)
            self.zeichnen(d)
            self.sende("z")
        return n, byte, erstes, zuletzt - t0

    def speichern(self, pfad):
        im = Image.new("RGB", (self.w, self.h))
        im.putdata([((p >> 11) * 255 // 31, (p >> 5 & 63) * 255 // 63, (p & 31) * 255 // 31) for p in self.bild])
        im.save(pfad)


def zeile(name, r):
    n, byte, erstes, dauer = r
    print(f"{name}: {n} Bilder, {byte / 1024:.1f} KB, erstes nach {erstes * 1000 if erstes else -1:.0f} ms, letztes nach {dauer * 1000:.0f} ms", flush=True)


def main():
    ip, ordner = sys.argv[1], sys.argv[2]
    os.makedirs(ordner, exist_ok=True)
    f = Fern(ip.split(","), int(sys.argv[3]) if len(sys.argv) > 3 else 900)
    print(f"Bildschirm {f.w} x {f.h}", flush=True)
    zeile("Anfang", f.laufen(8, 1.0))
    f.speichern(os.path.join(ordner, "fern_1.png"))
    f.sende("d485,31")
    f.sende("u")
    zeile("Minimieren", f.laufen(6, 1.0))
    f.speichern(os.path.join(ordner, "fern_2.png"))
    zeiten = []
    for i in range(10):
        f.sende("d40,340")
        f.sende("u")
        r = f.laufen(4, 0.6)
        zeile("Startmenue " + ("auf" if i % 2 == 0 else "zu"), r)
        zeiten.append(r[2] or 9.9)
        if i == 0:
            f.speichern(os.path.join(ordner, "fern_3.png"))
    print(f"Klick bis Bild: Mittel {sum(zeiten) / len(zeiten) * 1000:.0f} ms, hoechstens {max(zeiten) * 1000:.0f} ms")
    # Dauerlast: ein Finger zieht das Startmenue-Fenster nicht, sondern
    # streicht ueber den Desktop - hier zaehlt, dass nichts haengt
    zeile("Ruhe 5 s", f.laufen(5))
    f.s.close()
    print("FERTIG")


main()
