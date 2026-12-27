/* Schnelles u1·G + u2·Q auf der Kurve P-384 für Zertifikatsprüfungen.
 *
 * Der ECC-Baustein des ESP32-P4 kann nur P-192 und P-256. Mit mbedtls dauert
 * eine Prüfung auf P-384 rund 350 ms (jede kleine Multiplikation geht einzeln
 * durch den RSA-Baustein), und die verbreiteten Ketten von Let's Encrypt
 * brauchen drei davon pro Verbindung. Hier: feste 12 Worte, Reduktion nach
 * FIPS 186-4 D.2.4, beide Zahlen zugleich (Shamir) in 5-Bit-Fenstern.
 *
 * NUR für öffentliche Werte (Signaturen prüfen): Die Laufzeit hängt von den
 * Zahlen ab. Geprüft am PC gegen unabhängig berechnete Werte
 * (netsurf/tests/p384.txt). */
#include "p384.h"
#include <stdlib.h>
#include <string.h>

#define W 12
typedef uint32_t fe[W];
struct jac {
	fe x, y, z; /* z = 0: unendlich */
};
struct aff {
	fe x, y;
};

static const fe P = {0xffffffff, 0, 0, 0xffffffff, 0xfffffffe, 0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff};

/* 1·G, 3·G, … 15·G */
static const struct aff G_VIELFACHE[8] = {
	{{0x72760ab7, 0x3a545e38, 0xbf55296c, 0x5502f25d, 0x82542a38, 0x59f741e0, 0x8ba79b98, 0x6e1d3b62, 0xf320ad74, 0x8eb1c71e, 0xbe8b0537, 0xaa87ca22},
	 {0x90ea0e5f, 0x7a431d7c, 0x1d7e819d, 0x0a60b1ce, 0xb5f0b8c0, 0xe9da3113, 0x289a147c, 0xf8f41dbd, 0x9292dc29, 0x5d9e98bf, 0x96262c6f, 0x3617de4a}},
	{{0x0500c831, 0x02d7e5c7, 0x5026580d, 0xb408bbae, 0xd3566da6, 0xbea4f240, 0x202dcd06, 0xcb9d3910, 0x5fdc7d98, 0x64793c7e, 0x606ffa14, 0x077a41d4},
	 {0x0a2f1df1, 0xb65f2860, 0xe4b5d298, 0xc24abd6b, 0xdc111eac, 0xf7684c0e, 0x85115aa5, 0x8520b41c, 0x02a9fc99, 0x7d0bbe96, 0x0b0c4283, 0xc995f7ca}},
	{{0x836d84bc, 0x0abcdbc3, 0x1ca297e6, 0x37882f4a, 0xe56583b0, 0x4f6661cb, 0xbff98fc5, 0xf208e51d, 0xa025e467, 0x573cac5e, 0xc251c777, 0x11de24a2},
	 {0xe6c1713a, 0x184414ab, 0x0ae8fb33, 0x3177686d, 0xb6901aeb, 0x8c986533, 0x54d5dee8, 0x284b4477, 0x0a00e7c5, 0x0f5837e9, 0x7440f92d, 0x8fa696c7}},
	{{0x8fb6d0e1, 0x040f05b4, 0x55b9ebb2, 0x8b05526f, 0xfa7b1c50, 0x2d58cc9d, 0xfbea5ffa, 0xad6fe997, 0x234edffe, 0xf29f8ebf, 0x65ce4788, 0x283c1d73},
	 {0xc512ef8c, 0x64664cda, 0x32a78f9e, 0x30d84ede, 0x1dbd2256, 0xd9c92cd0, 0xed799729, 0x1a61d867, 0x8c169047, 0xba52efdb, 0x61e41b88, 0x9475c990}},
	{{0x1079118b, 0x5c55e446, 0xfee2b953, 0xc388528b, 0x85fb6e21, 0xc6cb1ee2, 0x1e6fd3ba, 0x2216f729, 0xb025b78f, 0xf1bf29b8, 0x049bcb3e, 0x8f0a39a4},
	 {0xac664af8, 0x262da4f9, 0xdfd51b68, 0x9e743efe, 0xaed9b302, 0xb7678854, 0xa3c400c6, 0x9a9b3d7c, 0x22c3a979, 0x452c4a53, 0x38b601d6, 0x62c77e14}},
	{{0x55b4ddd8, 0x26356f3b, 0x3afb81d6, 0x4749b66e, 0x892d3f8c, 0x56c9fd14, 0x5837c374, 0x7fe935ed, 0x904816c5, 0xda1eeec2, 0x7da7b998, 0x099056e2},
	 {0x38c5e0bb, 0x7d5dba81, 0x63aaff35, 0x5466d512, 0x1b52a325, 0x43ff93f4, 0xdfc363fd, 0x6fc4eed8, 0x4ac5e039, 0x68850554, 0x4e30ab96, 0x2e4c0c23}},
	{{0x3b5cbce7, 0xaaf1ca1e, 0xabd99f1b, 0x9ee5f441, 0xf0f11c13, 0x6267bcd1, 0xf01f873f, 0x9632bff9, 0x2ffcc6ab, 0xafdaf500, 0xb67aea5b, 0xa567ba97},
	 {0x36f429cc, 0x6423a127, 0x72218a7d, 0x776bcb82, 0x57857d66, 0x86329be0, 0x46932ec0, 0x51855950, 0xaf164ecc, 0x644e4147, 0x989f3318, 0xde1b38b3}},
	{{0x9606860b, 0x4b88701a, 0x10b6383b, 0xa849557a, 0xda7c4e9c, 0x5b21f9f7, 0xfff01c20, 0x22a94156, 0xd8135255, 0x8cc15c11, 0xb32b0105, 0xb3d13fc8},
	 {0x33f7bd62, 0x985d588d, 0xb284af50, 0x838d24f8, 0x73dfbfd9, 0x84d11143, 0x1d749af4, 0xeebac4a1, 0x36164b1b, 0x1b049b25, 0xdf9162a6, 0x152919e7}},
};

/* Alle Zahlen liegen in 0..2^384-1 und gelten modulo p. */

/* r + ueber·2^384, mit 2^384 = 2^128 + 2^96 - 2^32 + 1 (mod p) */
static void falten(fe r, int32_t ueber)
{
	while (ueber != 0) {
		int64_t t = (int64_t)r[0] + ueber;
		int i;
		r[0] = (uint32_t)t;
		t >>= 32;
		t += (int64_t)r[1] - ueber;
		r[1] = (uint32_t)t;
		t >>= 32;
		t += r[2];
		r[2] = (uint32_t)t;
		t >>= 32;
		t += (int64_t)r[3] + ueber;
		r[3] = (uint32_t)t;
		t >>= 32;
		t += (int64_t)r[4] + ueber;
		r[4] = (uint32_t)t;
		t >>= 32;
		for (i = 5; i < W && t != 0; i++) {
			t += r[i];
			r[i] = (uint32_t)t;
			t >>= 32;
		}
		ueber = (int32_t)t;
	}
}

static void plus(fe r, const fe a, const fe b)
{
	uint64_t t = 0;
	int i;
	for (i = 0; i < W; i++) {
		t += (uint64_t)a[i] + b[i];
		r[i] = (uint32_t)t;
		t >>= 32;
	}
	falten(r, (int32_t)t);
}

static void minus(fe r, const fe a, const fe b)
{
	int64_t t = 0;
	int i;
	for (i = 0; i < W; i++) {
		t += (int64_t)a[i] - b[i];
		r[i] = (uint32_t)t;
		t >>= 32;
	}
	falten(r, (int32_t)t);
}

static void kuerzen(fe r, const uint32_t c[2 * W])
{
	/* k(n) = c[n], als vorzeichenbehaftete 64 Bit */
#define k(n) ((int64_t)c[n])
	int64_t t;
	t = k(0) + k(12) + k(21) + k(20) - k(23);
	r[0] = (uint32_t)t;
	t = (t >> 32) + k(1) + k(13) + k(22) + k(23) - k(12) - k(20);
	r[1] = (uint32_t)t;
	t = (t >> 32) + k(2) + k(14) + k(23) - k(13) - k(21);
	r[2] = (uint32_t)t;
	t = (t >> 32) + k(3) + k(15) + k(12) + k(20) + k(21) - k(14) - k(22) - k(23);
	r[3] = (uint32_t)t;
	t = (t >> 32) + k(4) + 2 * k(21) + k(16) + k(13) + k(12) + k(20) + k(22) - k(15) - 2 * k(23);
	r[4] = (uint32_t)t;
	t = (t >> 32) + k(5) + 2 * k(22) + k(17) + k(14) + k(13) + k(21) + k(23) - k(16);
	r[5] = (uint32_t)t;
	t = (t >> 32) + k(6) + 2 * k(23) + k(18) + k(15) + k(14) + k(22) - k(17);
	r[6] = (uint32_t)t;
	t = (t >> 32) + k(7) + k(19) + k(16) + k(15) + k(23) - k(18);
	r[7] = (uint32_t)t;
	t = (t >> 32) + k(8) + k(20) + k(17) + k(16) - k(19);
	r[8] = (uint32_t)t;
	t = (t >> 32) + k(9) + k(21) + k(18) + k(17) - k(20);
	r[9] = (uint32_t)t;
	t = (t >> 32) + k(10) + k(22) + k(19) + k(18) - k(21);
	r[10] = (uint32_t)t;
	t = (t >> 32) + k(11) + k(23) + k(20) + k(19) - k(22);
	r[11] = (uint32_t)t;
#undef k
	falten(r, (int32_t)(t >> 32));
}

static void mal(fe r, const fe a, const fe b)
{
	uint32_t c[2 * W];
	int i, j;
	uint64_t t = 0;
	for (j = 0; j < W; j++) {
		t += (uint64_t)a[0] * b[j];
		c[j] = (uint32_t)t;
		t >>= 32;
	}
	c[W] = (uint32_t)t;
	for (i = 1; i < W; i++) {
		uint32_t x = a[i];
		t = 0;
		for (j = 0; j < W; j++) {
			t += (uint64_t)x * b[j] + c[i + j];
			c[i + j] = (uint32_t)t;
			t >>= 32;
		}
		c[i + W] = (uint32_t)t;
	}
	kuerzen(r, c);
}

static void quadrat(fe r, const fe a)
{
	/* die gemischten Produkte einmal, dann doppelt, dann die Quadrate */
	uint32_t c[2 * W];
	int i, j;
	uint64_t t = 0;
	uint32_t oben = 0;
	c[0] = 0;
	for (j = 1; j < W; j++) {
		t += (uint64_t)a[0] * a[j];
		c[j] = (uint32_t)t;
		t >>= 32;
	}
	c[W] = (uint32_t)t;
	for (i = 1; i < W - 1; i++) {
		uint32_t x = a[i];
		t = 0;
		for (j = i + 1; j < W; j++) {
			t += (uint64_t)x * a[j] + c[i + j];
			c[i + j] = (uint32_t)t;
			t >>= 32;
		}
		c[i + W] = (uint32_t)t;
	}
	c[2 * W - 1] = 0;
	t = 0;
	for (i = 0; i < W; i++) {
		uint64_t q = (uint64_t)a[i] * a[i];
		uint32_t u = c[2 * i], v = c[2 * i + 1];
		t += (uint64_t)((u << 1) | oben) + (uint32_t)q;
		c[2 * i] = (uint32_t)t;
		t >>= 32;
		t += (uint64_t)((v << 1) | (u >> 31)) + (uint32_t)(q >> 32);
		c[2 * i + 1] = (uint32_t)t;
		t >>= 32;
		oben = v >> 31;
	}
	kuerzen(r, c);
}

/* auf 0..p-1 bringen */
static void eindeutig(fe r)
{
	fe d;
	int64_t t = 0;
	int i;
	for (i = 0; i < W; i++) {
		t += (int64_t)r[i] - P[i];
		d[i] = (uint32_t)t;
		t >>= 32;
	}
	if (t == 0)
		memcpy(r, d, sizeof d);
}

static bool ist_null(const fe a)
{
	fe t;
	uint32_t o = 0;
	int i;
	memcpy(t, a, sizeof t);
	eindeutig(t);
	for (i = 0; i < W; i++)
		o |= t[i];
	return o == 0;
}

static void verdoppeln(struct jac *r, const struct jac *a)
{
	fe delta, gamma, beta, alpha, t, u;
	quadrat(delta, a->z);
	quadrat(gamma, a->y);
	mal(beta, a->x, gamma);
	minus(t, a->x, delta);
	plus(u, a->x, delta);
	mal(alpha, t, u);
	plus(t, alpha, alpha);
	plus(alpha, alpha, t);
	plus(t, a->y, a->z);
	quadrat(u, t);
	minus(u, u, gamma);
	minus(r->z, u, delta);
	plus(beta, beta, beta);
	plus(beta, beta, beta); /* 4·beta */
	quadrat(t, alpha);
	minus(t, t, beta);
	minus(r->x, t, beta);
	minus(t, beta, r->x);
	mal(u, alpha, t);
	quadrat(t, gamma);
	plus(t, t, t);
	plus(t, t, t);
	plus(t, t, t);
	minus(r->y, u, t);
}

/* r += (bx, by, bz); bz NULL = 1. Der Punkt ist nicht unendlich. */
static void dazu(struct jac *r, const fe bx, const fe by, const fe *bz, bool negativ)
{
	fe zz1, zz2, u1, u2, s1, s2, h, hh, hhh, v, t;
	fe yn;
	if (negativ) {
		memset(t, 0, sizeof t);
		minus(yn, t, by);
	} else {
		memcpy(yn, by, sizeof yn);
	}
	if (ist_null(r->z)) {
		memcpy(r->x, bx, sizeof(fe));
		memcpy(r->y, yn, sizeof(fe));
		memset(r->z, 0, sizeof(fe));
		if (bz != NULL)
			memcpy(r->z, *bz, sizeof(fe));
		else
			r->z[0] = 1;
		return;
	}
	quadrat(zz1, r->z);
	mal(u2, bx, zz1);
	mal(t, r->z, zz1);
	mal(s2, yn, t);
	if (bz != NULL) {
		quadrat(zz2, *bz);
		mal(u1, r->x, zz2);
		mal(t, *bz, zz2);
		mal(s1, r->y, t);
	} else {
		memcpy(u1, r->x, sizeof u1);
		memcpy(s1, r->y, sizeof s1);
	}
	minus(h, u2, u1);
	minus(s2, s2, s1); /* R */
	if (ist_null(h)) {
		if (ist_null(s2)) {
			struct jac a = *r;
			verdoppeln(r, &a);
		} else {
			memset(r, 0, sizeof *r);
		}
		return;
	}
	quadrat(hh, h);
	mal(hhh, h, hh);
	mal(v, u1, hh);
	mal(t, r->z, h);
	if (bz != NULL)
		mal(r->z, t, *bz);
	else
		memcpy(r->z, t, sizeof t);
	quadrat(t, s2);
	minus(t, t, hhh);
	minus(t, t, v);
	minus(r->x, t, v);
	minus(t, v, r->x);
	mal(u1, s2, t);
	mal(t, s1, hhh);
	minus(r->y, u1, t);
}

/* 1/a = a^(p-2) */
static void kehrwert(fe r, const fe a)
{
	/* p-2 = 2^384 - 2^128 - 2^96 + 2^32 - 3, von oben Bit für Bit */
	fe e, x;
	int i;
	memcpy(e, P, sizeof e);
	e[0] -= 2;
	memcpy(x, a, sizeof x);
	for (i = 382; i >= 0; i--) {
		quadrat(x, x);
		if ((e[i / 32] >> (i % 32)) & 1)
			mal(x, x, a);
	}
	memcpy(r, x, sizeof x);
}

/* k in Ziffern -15, -13 … 15 und 0, höchstens jede fünfte nicht null */
static int ziffern(int8_t z[W * 32 + 1], const uint32_t k[W])
{
	uint32_t a[W + 1];
	int n = 0, i;
	memcpy(a, k, W * sizeof *a);
	a[W] = 0;
	for (;;) {
		uint32_t o = 0;
		int d = 0;
		for (i = 0; i <= W; i++)
			o |= a[i];
		if (o == 0)
			return n;
		if (a[0] & 1) {
			int64_t t;
			d = (int)(a[0] & 31);
			if (d >= 16)
				d -= 32;
			t = -(int64_t)d;
			for (i = 0; i <= W && t != 0; i++) {
				t += a[i];
				a[i] = (uint32_t)t;
				t >>= 32;
			}
		}
		z[n++] = (int8_t)d;
		for (i = 0; i < W; i++)
			a[i] = (a[i] >> 1) | (a[i + 1] << 31);
		a[W] >>= 1;
	}
}

struct arbeit {
	struct jac q[8]; /* 1·Q, 3·Q, … 15·Q */
	struct jac r, d;
	int8_t zg[W * 32 + 1], zq[W * 32 + 1];
};

int esp32os_p384(uint32_t rx[W], uint32_t ry[W], const uint32_t u1[W], const uint32_t u2[W], const uint32_t qx[W], const uint32_t qy[W])
{
	struct arbeit *a = calloc(1, sizeof *a);
	int ng, nq, i, erg;
	if (a == NULL)
		return -1;
	ng = ziffern(a->zg, u1);
	nq = ziffern(a->zq, u2);
	memcpy(a->q[0].x, qx, sizeof(fe));
	memcpy(a->q[0].y, qy, sizeof(fe));
	a->q[0].z[0] = 1;
	if (nq > 0) {
		verdoppeln(&a->d, &a->q[0]);
		for (i = 1; i < 8; i++) {
			a->q[i] = a->d;
			dazu(&a->q[i], a->q[i - 1].x, a->q[i - 1].y, &a->q[i - 1].z, false);
		}
	}
	for (i = (ng > nq ? ng : nq) - 1; i >= 0; i--) {
		int d;
		a->d = a->r;
		verdoppeln(&a->r, &a->d);
		d = i < ng ? a->zg[i] : 0;
		if (d != 0) {
			const struct aff *p = &G_VIELFACHE[(d < 0 ? -d : d) / 2];
			dazu(&a->r, p->x, p->y, NULL, d < 0);
		}
		d = i < nq ? a->zq[i] : 0;
		if (d != 0) {
			const struct jac *p = &a->q[(d < 0 ? -d : d) / 2];
			dazu(&a->r, p->x, p->y, &p->z, d < 0);
		}
	}
	if (ist_null(a->r.z)) {
		erg = 0;
	} else {
		fe z, zz;
		kehrwert(z, a->r.z);
		quadrat(zz, z);
		mal(rx, a->r.x, zz);
		mal(zz, zz, z);
		mal(ry, a->r.y, zz);
		eindeutig(rx);
		eindeutig(ry);
		erg = 1;
	}
	free(a);
	return erg;
}
