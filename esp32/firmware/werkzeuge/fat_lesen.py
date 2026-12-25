"""Abbild der Partition `daten` (FAT mit Verschleissausgleich von ESP-IDF) lesen.
   python -I fat_lesen.py <abbild> [pfad-zum-ausgeben ...]"""
import struct, sys

roh = open(sys.argv[1], 'rb').read()
SEK = 4096
voll = len(roh)
zust = 64 + (voll // SEK) * 16
zust = (zust + SEK - 1) // SEK * SEK
cfg = voll - SEK
s2, s1 = cfg - zust, cfg - 2 * zust
nutz = ((voll - 2 * zust - SEK) // SEK - 1) * SEK


def zustand(a):
    f = struct.unpack_from('<8I', roh, a)
    pos = 0
    while pos < voll // SEK and roh[a + 64 + pos * 16: a + 80 + pos * 16] != b'\xff' * 16:
        pos += 1
    return dict(max_pos=f[1], move=f[2], access=f[3], max_count=f[4], version=f[6]), pos


z1, p1 = zustand(s1)
z2, p2 = zustand(s2)
print('Verschleissausgleich', z1, 'Stelle', p1, '| Kopie', z2, 'Stelle', p2)
pos, move = p1, z1['move']


def lesen(addr, n):
    aus = bytearray()
    while n:
        r = (addr + nutz - move * SEK) % nutz
        r = r + SEK if r >= pos * SEK else r
        k = min(n, SEK - addr % SEK)
        aus += roh[r:r + k]
        addr += k
        n -= k
    return bytes(aus)


b = lesen(0, 512)
bps, spc, res, nfat, wurzel, tot16, med, fatsz = struct.unpack_from('<HBHBHHBH', b, 11)
tot = tot16 or struct.unpack_from('<I', b, 32)[0]
print('FAT: Sektor', bps, 'je Cluster', spc, 'FATs', nfat, 'Wurzel', wurzel, 'Sektoren', tot, 'FAT-Sektoren', fatsz)
fat_ab = res * bps
wurzel_ab = fat_ab + nfat * fatsz * bps
daten_ab = wurzel_ab + (wurzel * 32 + bps - 1) // bps * bps
cluster = (tot * bps - daten_ab) // (spc * bps)
fat = lesen(fat_ab, fatsz * bps)
fat2 = lesen(fat_ab + fatsz * bps, fatsz * bps) if nfat > 1 else fat
print('Cluster', cluster, 'zu', spc * bps, 'Byte; beide FATs gleich:', fat == fat2)
ist12 = cluster < 4085


def naechster(c):
    if ist12:
        v = struct.unpack_from('<H', fat, c * 3 // 2)[0]
        return v >> 4 if c & 1 else v & 0xFFF
    return struct.unpack_from('<H', fat, c * 2)[0]


ENDE = 0xFF8 if ist12 else 0xFFF8
frei = sum(naechster(c) == 0 for c in range(2, cluster + 2))
print('frei', frei, 'Cluster =', frei * spc * bps // 1024, 'KB')


def kette(c):
    v = []
    while 2 <= c < cluster + 2 and len(v) <= cluster:
        v.append(c)
        c = naechster(c)
    return v, c


def inhalt(c, n=None):
    v, _ = kette(c)
    d = b''.join(lesen(daten_ab + (k - 2) * spc * bps, spc * bps) for k in v)
    return d if n is None else d[:n]


belegt = set()
dateien = {}


def ordner(d, pfad, tiefe=0):
    lang = []
    for i in range(0, len(d), 32):
        e = d[i:i + 32]
        if e[0] == 0:
            break
        if e[0] == 0xE5:
            if e[11] != 0x0F:
                name = '?' + e[1:8].decode('cp850', 'replace').rstrip() + '.' + e[8:11].decode('cp850', 'replace').rstrip()
                gr = struct.unpack_from('<I', e, 28)[0]
                geloescht.append((pfad + '/' + name, gr, e))
            lang = []
            continue
        if e[11] == 0x0F:
            lang.insert(0, (e[1:11] + e[14:26] + e[28:32]).decode('utf-16le', 'replace'))
            continue
        name = ''.join(lang).split('\0')[0].rstrip('\uffff') if lang else (e[:8].decode('cp850', 'replace').rstrip() + ('.' + e[8:11].decode('cp850', 'replace').rstrip() if e[8:11].strip() else ''))
        lang = []
        if name in ('.', '..') or e[11] & 8:
            continue
        zeit, tag, c, gr = struct.unpack_from('<HHHI', e, 22)
        stempel = f'{1980 + (tag >> 9)}-{tag >> 5 & 15:02}-{tag & 31:02} {zeit >> 11:02}:{zeit >> 5 & 63:02}'
        v, letzt = kette(c) if c else ([], ENDE)
        doppelt = belegt & set(v)
        belegt.update(v)
        fehler = '' if (letzt >= ENDE and not doppelt) else f'  KETTE KAPUTT (Ende {letzt:#x}, doppelt {len(doppelt)})'
        if e[11] & 16:
            print(f'{"  " * tiefe}[{name}]  {stempel}{fehler}')
            ordner(inhalt(c), pfad + '/' + name, tiefe + 1)
        else:
            soll = (gr + spc * bps - 1) // (spc * bps)
            if soll != len(v):
                fehler += f'  LAENGE: {soll} Cluster erwartet, {len(v)} da'
            print(f'{"  " * tiefe}{name}  {gr} B  {stempel}{fehler}')
            dateien[pfad + '/' + name] = (c, gr)


geloescht = []
ordner(lesen(wurzel_ab, wurzel * 32), '')
verloren = [c for c in range(2, cluster + 2) if naechster(c) != 0 and c not in belegt]
print('verlorene Cluster (belegt, aber zu keiner Datei):', len(verloren), '=', len(verloren) * spc * bps // 1024, 'KB')
print('geloeschte Eintraege:', [(p, g) for p, g, _ in geloescht][:60])
for p in sys.argv[2:]:
    if p in dateien:
        print('=====', p)
        sys.stdout.write(inhalt(*dateien[p]).decode('utf-8', 'replace'))
