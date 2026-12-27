"""Eine Datei für `kern::packen::eingebaut` packen: 4 Byte Grösse, dahinter
DEFLATE. Mehrere Dateien kommen hintereinander in eine.

    python packen.py <Ausgabe.z> <Eingabe> [<Eingabe> …]
"""

import sys
import zlib


def packen(daten):
    beste = None
    for art in (zlib.Z_DEFAULT_STRATEGY, zlib.Z_FILTERED, zlib.Z_HUFFMAN_ONLY):
        c = zlib.compressobj(9, zlib.DEFLATED, -15, 9, art)
        z = c.compress(daten) + c.flush()
        if beste is None or len(z) < len(beste):
            beste = z
    return len(daten).to_bytes(4, "little") + beste


if __name__ == "__main__":
    daten = b"".join(open(f, "rb").read() for f in sys.argv[2:])
    z = packen(daten)
    open(sys.argv[1], "wb").write(z)
    print(sys.argv[1], len(daten), "->", len(z))
