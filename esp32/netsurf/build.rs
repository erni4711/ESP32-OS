//! Übersetzt NetSurf (Upstream 3.11, vorbereitet von
//! `werkzeuge/quellen_holen.py` unter `C:\ns\3.11`, anders mit
//! `NETSURF_QUELLEN`) mit QuickJS-ng und der ESP32-OS-Anbindung.
//!
//! Die Quellgruppen (je eine Bibliothek mit eigenen Pfaden und Defines)
//! stehen einmal in [`gruppen`]: Am PC übersetzt dieses Skript sie mit
//! clang-cl; für das Board schreibt es dieselben Gruppen als CMake-Liste
//! `<Quellen>/erzeugt/netsurf_quellen.cmake`, die die ESP-IDF-Komponente
//! `firmware/komponenten/netsurf` einliest – beide Bauten übersetzen so
//! genau dieselben Dateien. Quelllisten der Bibliotheken liest es wie das
//! Upstream-Buildsystem aus den `DIR_SOURCES` der Makefiles unter `src/`.

use std::path::{Path, PathBuf};

fn quellen() -> PathBuf {
    println!("cargo:rerun-if-env-changed=NETSURF_QUELLEN");
    let p = PathBuf::from(std::env::var("NETSURF_QUELLEN").unwrap_or_else(|_| r"C:\ns\3.11".into()));
    assert!(p.join(".fertig").exists(), "NetSurf-Quellen fehlen: python esp32/netsurf/werkzeuge/quellen_holen.py");
    p
}

/// `DIR_SOURCES` aller Makefiles unter `bib/src` (wie `Makefile.subdir`).
fn dir_sources(bib: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut stapel = vec![bib.join("src")];
    while let Some(d) = stapel.pop() {
        let mut eintraege: Vec<_> = std::fs::read_dir(&d).expect("Ordner").flatten().map(|e| e.path()).collect();
        eintraege.sort();
        for e in &eintraege {
            if e.is_dir() {
                stapel.push(e.clone());
            }
        }
        let mk = d.join("Makefile");
        if let Ok(t) = std::fs::read_to_string(&mk) {
            let t = t.replace("\\\r\n", " ").replace("\\\n", " ");
            for z in t.lines() {
                let z = z.trim_start();
                if let Some(rest) = z.strip_prefix("DIR_SOURCES") {
                    let rest = rest.trim_start().trim_start_matches(':').trim_start_matches('+').trim_start_matches('=');
                    v.extend(rest.split_whitespace().filter(|w| w.ends_with(".c")).map(|w| d.join(w)));
                }
            }
        }
    }
    v.sort();
    v
}

/// Wie die Quellen einer Gruppe den Programm-Modus bekommen (32 Bit).
#[derive(Clone, Copy, PartialEq)]
enum Modus {
    /// compat/gemeinsam/ns_programm.h: Speicher aus dem Heap des Programms
    Voll,
    /// nur compat/gemeinsam/ns_abschnitt.h (QuickJS: Speicher über
    /// JS_NewRuntime2, die Makros vertrügen sich nicht mit windows.h)
    Abschnitt,
    /// ohne (c/programm_daten.c: liegt ausserhalb des Abschnitts)
    Ohne,
}

/// Eine Bibliothek: Dateien, Pfade, Defines.
#[derive(Clone)]
struct Gruppe {
    name: &'static str,
    dateien: Vec<PathBuf>,
    /// nur in den PC-Tests (Proben)
    proben: Vec<PathBuf>,
    pfade: Vec<PathBuf>,
    defines: Vec<(String, Option<String>)>,
    /// compat/esp32os_compat.h voranstellen (nur MSVC)
    msvc_compat: bool,
    modus: Modus,
}

impl Gruppe {
    fn neu(name: &'static str, modus: Modus) -> Self {
        Gruppe { name, dateien: Vec::new(), proben: Vec::new(), pfade: Vec::new(), defines: Vec::new(), msvc_compat: true, modus }
    }
    fn d(&mut self, n: &str, w: Option<&str>) -> &mut Self {
        self.defines.push((n.into(), w.map(Into::into)));
        self
    }
    fn p(&mut self, p: impl AsRef<Path>) -> &mut Self {
        self.pfade.push(p.as_ref().to_path_buf());
        self
    }
    fn f(&mut self, f: impl AsRef<Path>) -> &mut Self {
        self.dateien.push(f.as_ref().to_path_buf());
        self
    }
    /// Defines wie die Upstream-Makefiles (Release, clang/gcc)
    fn standard(&mut self) -> &mut Self {
        self.d("_DEFAULT_SOURCE", None).d("NDEBUG", None);
        // (css_rule: der Zeiger darin genügt; `aligned` allein meint 16 Byte)
        self.d("_ALIGNED", Some("__attribute__((aligned(4)))")).d("STMTEXPR", Some("1"));
        self.d("_USE_MATH_DEFINES", None)
    }
}

/// Alle Gruppen. `board`: Einstellungen fürs Board (Ressourcenpfad, keine
/// Proben), sonst für die PC-Tests. `aus`: Ordner für erzeugte Köpfe
/// (dom/bindings/hubbub, vorspann.h).
fn gruppen(q: &Path, aus: &Path, board: bool) -> Vec<Gruppe> {
    let bib = |n: &str| q.join(n);
    let hier = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let c = |f: &str| hier.join("c").join(f);
    let inc = aus.join("include");
    let qjs = q.parent().expect("NetSurf-Quellen in einem Ordner").join("quickjs-0.18.0");
    let zlib = q.parent().expect("NetSurf-Quellen in einem Ordner").join("zlib-1.4");
    let mut v = Vec::new();

    // libwapcaplet, libparserutils, libhubbub, libdom (+ Hubbub-Anbindung)
    let mut g = Gruppe::neu("netsurf_dom", Modus::Voll);
    g.p(&inc);
    for n in ["libwapcaplet", "libparserutils", "libhubbub", "libcss", "libdom"] {
        g.p(bib(n).join("include")).p(bib(n).join("src"));
    }
    g.p(bib("libdom")).standard().d("WITHOUT_ICONV_FILTER", None).d("WITH_HUBBUB_BINDING", None);
    for n in ["libwapcaplet", "libparserutils", "libhubbub", "libdom"] {
        for f in dir_sources(&bib(n)) {
            // B7: als Kopie (dom_textarea_kopie)
            if f.ends_with("html/html_text_area_element.c") || f.ends_with("html/html_document.c") || f.ends_with("core/element.c") || f.ends_with("core/node.c") {
                continue;
            }
            // Z74: Zeichentabelle gepackt (hubbub_zeichen_kopie)
            if f.ends_with("src/tokeniser/entities.c") {
                g.f(hubbub_zeichen_kopie(q, &aus.join("dom")));
                continue;
            }
            if f.ends_with("src/input/filter.c") {
                g.f(eingabefilter_kopie(&bib(n), &aus.join("dom")));
                continue;
            }
            if f.ends_with("src/treebuilder/in_body.c") {
                g.f(hubbub_leere_kopie(&bib(n), &aus.join("dom")));
                continue;
            }
            if f.ends_with("src/charset/aliases.c") {
                g.f(zeichensatz_kopie(&bib(n), &aus.join("dom")));
                continue;
            }
            g.f(f);
        }
    }
    g.f(dom_parser_kopie(q, &aus.join("dom")));
    g.f(dom_textarea_kopie(q, &aus.join("dom")));
    g.f(dom_dokument_kopie(q, &aus.join("dom")));
    g.f(dom_element_kopie(q, &aus.join("dom")));
    g.f(dom_knoten_kopie(q, &aus.join("dom")));
    g.proben.push(c("probe.c"));
    g.proben.push(c("probe_zeichen.c"));
    v.push(g);

    // libcss eigens: gleichnamige Dateien wie libhubbub (charset/detect.c …)
    let mut g = Gruppe::neu("netsurf_css", Modus::Voll);
    for n in ["libwapcaplet", "libparserutils", "libcss"] {
        g.p(bib(n).join("include"));
    }
    g.p(bib("libcss").join("src")).standard();
    let mut autogen: Vec<PathBuf> = std::fs::read_dir(bib("libcss").join("src/parse/properties"))
        .expect("libcss")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("autogenerated_") && n.ends_with(".c")))
        .collect();
    autogen.sort();
    for f in dir_sources(&bib("libcss")).into_iter().chain(autogen) {
        // Q3: language.c als geprüfte Kopie (meldet verworfene Deklarationen);
        // Extremtest 07.12.: select/select.c als Kopie (Fehlerpfad);
        // select/unit.c: vh und vw; arena.c, helpers.c: Zähler (css_zaehler_kopien)
        if ["src/parse/language.c", "src/parse/parse.c", "src/parse/mq.c", "src/stylesheet.c", "src/select/select.c", "src/select/hash.c", "src/select/unit.c", "src/select/arena.c", "src/select/properties/clip.c", "src/select/properties/helpers.c", "src/parse/properties/utils.c", "src/parse/properties/stroke_opacity.c"].iter().any(|k| f.ends_with(k)) {
            continue;
        }
        g.f(f);
    }
    g.f(css_sprache_kopie(&bib("libcss"), &aus.join("css"))).f(c("css_luecken.c"));
    g.f(css_medien_kopie(&bib("libcss"), &aus.join("css"))).f(css_rang_kopie(&bib("libcss"), &aus.join("css")));
    g.f(css_auswahl_kopie(&bib("libcss"), &aus.join("css"))).f(css_hash_kopie(&bib("libcss"), &aus.join("css")));
    g.f(css_einheiten_kopie(&bib("libcss"), &aus.join("css"))).f(css_ebene_kopie(&bib("libcss"), &aus.join("css")));
    g.f(css_zerleger_kopie(&bib("libcss"), &aus.join("css")));
    for f in css_zaehler_kopien(&bib("libcss"), &aus.join("css")) {
        g.f(f);
    }
    v.push(g);

    // libnsutils, libnsbmp, libnsgif (je eigene Bibliothek)
    for (n, name) in [("libnsutils", "netsurf_nsutils"), ("libnsbmp", "netsurf_nsbmp"), ("libnsgif", "netsurf_nsgif")] {
        let mut g = Gruppe::neu(name, Modus::Voll);
        g.p(bib(n).join("include")).p(bib(n).join("src")).standard();
        for f in dir_sources(&bib(n)) {
            // Fand ein GIF keinen Platz, versucht es das nächste Zeichnen wieder
            if n == "libnsgif" && f.ends_with("gif.c") {
                g.f(kopie_aus(
                    &bib(n),
                    aus,
                    "src/gif.c",
                    "nsgif_bild.c",
                    &[(
                        "\tgif->decoded_frame = frame_idx;\n\n\tbitmap = nsgif__bitmap_get(gif);\n\tif (bitmap == NULL) {\n\t\treturn NSGIF_ERR_OOM;\n\t}\n",
                        "\tbitmap = nsgif__bitmap_get(gif);\n\tif (bitmap == NULL) {\n\t\treturn NSGIF_ERR_OOM;\n\t}\n\tgif->decoded_frame = frame_idx;\n",
                    )],
                ));
                continue;
            }
            g.f(f);
        }
        v.push(g);
    }

    // libnsfb: Kern und Plotter; Flächen surface.c + ram.c (die übrigen
    // brauchen SDL, X, VNC, Wayland); „esp32os“ kommt mit dem Frontend
    let mut g = Gruppe::neu("netsurf_nsfb", Modus::Voll);
    let nsfb = bib("libnsfb");
    g.p(nsfb.join("include")).p(nsfb.join("src")).standard();
    // Gezeichnet wird auf dem Gerät in RGB565 und in Bitmaps (XBGR/ABGR): Die
    // Zeichner für 8 Bit und XRGB bleiben dort weg (10 KB). Am PC gibt der
    // Bildschirm der Tests XRGB vor.
    for f in dir_sources(&nsfb).into_iter().filter(|f| !board || !["8bpp.c", "32bpp-xrgb8888.c"].iter().any(|n| f.ends_with(n))) {
        g.f(if board && f.ends_with("src/plot/generic.c") { zeichner_kopie(q, &aus.join("nsfb")) } else { f });
    }
    g.f(nsfb.join("src/surface/surface.c")).f(nsfb.join("src/surface/ram.c"));
    g.proben.push(c("probe_fb.c"));
    v.push(g);

    // QuickJS-ng 0.18.0 als Amalgam
    let mut g = Gruppe::neu("netsurf_quickjs", Modus::Abschnitt);
    g.msvc_compat = false;
    // B-Review: ohne NDEBUG bräche assert(gc_obj_list leer) in
    // JS_FreeRuntime das ganze Programm ab, wenn eine JS-Hülle verloren ging
    // (Laufzeit je Dokument seit B10) – lieber ein kleines Leck
    // Z74: über c/qjs/quickjs-amalgam.c (bindet das Amalgam ein und reicht
    // dessen Unicode-Tabellen an utils/idna.c durch)
    let qjs_kopie = aus.join("qjs");
    // Den Quelltext der Funktionen nicht immer aufheben (js_quickjs.c,
    // `text_noetig`)
    lokale_aenderungen(
        &kopie_aus(&qjs, &qjs_kopie, "quickjs-amalgam.c", "quickjs-amalgam.c", &[
            // K350: Ein grosses Skript zu übersetzen dauert am Board bis 1,1 s;
            // dazwischen wirkt das Kreuz
            (
                "static __exception int next_token(JSParseState *s)\n{\n",
                "static __exception int next_token(JSParseState *s)\n{\n    static unsigned ns_n;\n    if ((++ns_n & 63) == 0)\n        ns_zwischendurch();\n",
            ),
            (
                "static JSValue js_create_function(JSContext *ctx, JSFunctionDef *fd)\n{\n",
                "static JSValue js_create_function(JSContext *ctx, JSFunctionDef *fd)\n{\n    ns_zwischendurch();\n",
            ),
            // Keine Sperre für Atomics: Es gibt nur einen Faden mit JavaScript,
            // `Atomics.wait` ist verboten. Jeder Start des Browsers legte sonst
            // eine an, die im internen Speicher liegen blieb.
            ("static void js__atomics_init(void) {\n    js_mutex_init(&js_atomics_mutex);\n", "static void js__atomics_init(void) {\n"),
            ("        js_mutex_lock(&js_atomics_mutex);\n        init_list_head(&waiter_list);\n", "        init_list_head(&waiter_list);\n"),
            ("        js_mutex_unlock(&js_atomics_mutex);\n    }\n    return js_int32(n);\n", "    }\n    return js_int32(n);\n"),
            (
                "s->last_ptr - ptr;\n            fd->source = js_strndup(ctx, (const char *)ptr, fd->source_len);\n            if (!fd->source)\n                goto fail;\n",
                "s->last_ptr - ptr;\n            fd->source = ns_js_ohne_text ? NULL : js_strndup(ctx, (const char *)ptr, fd->source_len);\n            if (fd->source == NULL && ns_js_ohne_text)\n                fd->source_len = 0;\n            else if (!fd->source)\n                goto fail;\n",
            ),
            (
                "s->buf_ptr - ptr;\n        fd->source = js_strndup(ctx, (const char *)ptr, fd->source_len);\n        if (!fd->source)\n            goto fail;\n",
                "s->buf_ptr - ptr;\n        fd->source = ns_js_ohne_text ? NULL : js_strndup(ctx, (const char *)ptr, fd->source_len);\n        if (fd->source == NULL && ns_js_ohne_text)\n            fd->source_len = 0;\n        else if (!fd->source)\n            goto fail;\n",
            ),
            (
                "    ctor_fd->source = js_strndup(ctx, (const char *)class_start_ptr, ctor_fd->source_len);\n    if (!ctor_fd->source)\n        goto fail;\n",
                "    ctor_fd->source = ns_js_ohne_text ? NULL : js_strndup(ctx, (const char *)class_start_ptr, ctor_fd->source_len);\n    if (ctor_fd->source == NULL && ns_js_ohne_text)\n        ctor_fd->source_len = 0;\n    else if (!ctor_fd->source)\n        goto fail;\n",
            ),
            // Auch keine Zeilen und Spalten: 9 Bytes je Stelle beim Übersetzen
            (
                "    DynBuf *bc = &fd->byte_code;\n\n    dbuf_putc(bc, OP_source_loc);\n",
                "    DynBuf *bc = &fd->byte_code;\n\n    if (ns_js_ohne_text)\n        return;\n    dbuf_putc(bc, OP_source_loc);\n",
            ),
            // Puffer fertig gelesener Funktionen auf ihr Mass kürzen (sie warten
            // auf die äusserste)
            (
                "done:\n    s->cur_func = fd->parent;\n",
                "done:\n    if (fd->byte_code.size > 0 && fd->byte_code.allocated_size > fd->byte_code.size) {\n        uint8_t *kurz = js_realloc_rt(ctx->rt, fd->byte_code.buf, fd->byte_code.size);\n        if (kurz != NULL) {\n            fd->byte_code.buf = kurz;\n            fd->byte_code.allocated_size = fd->byte_code.size;\n        }\n    }\n    s->cur_func = fd->parent;\n",
            ),
            // Eigene 4-KB-Fächer für kleine Blöcke: Nach grossen Skripten blieb
            // ein Drittel davon ungenutzt belegt. Nur Objekte und noch Kleineres
            // liegen darin (ganz ohne liefen Skripte dreimal so lange); den Rest
            // fasst der Heap des Programms zusammen.
            (
                "#define JS_ARENA_MAX_SMALL_SIZE    512\n",
                "#define JS_ARENA_MAX_SMALL_SIZE    72\n",
            ),
            // Die Verwaltungssätze der Funktionen (rund 400 B) leben nur beim
            // Übersetzen, die fertigen Funktionen dazwischen bleiben. Einzeln
            // liessen sie Tausende kleiner Löcher zurück; darum in Gruppen.
            (
                "    JSArenaState arena_state;\n    const char *rt_info;\n",
                "    JSArenaState arena_state;\n    struct NsFach *ns_fach; /* angefangene Gruppe von JSFunctionDef */\n    const char *rt_info;\n",
            ),
            (
                "static JSFunctionDef *js_new_function_def(JSContext *ctx,\n                                          JSFunctionDef *parent,\n                                          bool is_eval,\n                                          bool is_func_expr,\n                                          const char *filename,\n                                          int line_num,\n                                          int col_num);\n",
                "static JSFunctionDef *js_new_function_def(JSContext *ctx,\n                                          JSFunctionDef *parent,\n                                          bool is_eval,\n                                          bool is_func_expr,\n                                          const char *filename,\n                                          int line_num,\n                                          int col_num);\n\n/* Gruppe von JSFunctionDef: der Reihe nach vergeben, freigegeben mit dem\n   letzten Satz */\n#define NS_FACH_ZAHL 10\ntypedef struct NsFach {\n    int vergeben, belegt;\n    struct NsFachSatz {\n        struct NsFach *fach;\n        JSFunctionDef fd;\n    } satz[NS_FACH_ZAHL];\n} NsFach;\n\nstatic JSFunctionDef *ns_fd_neu(JSContext *ctx)\n{\n    JSRuntime *rt = ctx->rt;\n    NsFach *f = rt->ns_fach;\n    struct NsFachSatz *s;\n\n    if (f == NULL || f->vergeben == NS_FACH_ZAHL) {\n        f = js_malloc(ctx, sizeof(*f));\n        if (f == NULL)\n            return NULL;\n        f->vergeben = f->belegt = 0;\n        rt->ns_fach = f;\n    }\n    s = &f->satz[f->vergeben++];\n    f->belegt++;\n    s->fach = f;\n    memset(&s->fd, 0, sizeof(s->fd));\n    return &s->fd;\n}\n\nstatic void ns_fd_weg(JSContext *ctx, JSFunctionDef *fd)\n{\n    NsFach *f = container_of(fd, struct NsFachSatz, fd)->fach;\n\n    if (--f->belegt > 0)\n        return;\n    if (ctx->rt->ns_fach == f)\n        ctx->rt->ns_fach = NULL;\n    js_free(ctx, f);\n}\n",
            ),
            (
                "    fd = js_mallocz(ctx, sizeof(*fd));\n",
                "    fd = ns_fd_neu(ctx);\n",
            ),
            (
                "        /* remove in parent list */\n        list_del(&fd->link);\n    }\n    js_free(ctx, fd);\n",
                "        /* remove in parent list */\n        list_del(&fd->link);\n    }\n    ns_fd_weg(ctx, fd);\n",
            ),
            (
                "        list_del(&fd->link);\n    }\n\n    js_free(ctx, fd);\n    return JS_MKPTR(JS_TAG_FUNCTION_BYTECODE, b);\n",
                "        list_del(&fd->link);\n    }\n\n    ns_fd_weg(ctx, fd);\n    return JS_MKPTR(JS_TAG_FUNCTION_BYTECODE, b);\n",
            ),
        ]),
        "js_fix.local.txt",
    );
    g.p(&qjs_kopie).p(&qjs).d("NDEBUG", None).f(c("qjs/quickjs-amalgam.c"));
    g.proben.push(c("probe_js.c"));
    v.push(g);

    // zlib 1.4 (gz*: utils/hashtable.c liest die Messages über gzopen)
    let mut g = Gruppe::neu("netsurf_zlib", Modus::Voll);
    g.msvc_compat = false;
    g.p(&zlib);
    for f in "adler32 crc32 deflate infback inffast inflate inftrees trees zutil compress uncompr gzclose gzlib gzread gzwrite".split_whitespace() {
        g.f(zlib.join(format!("{f}.c")));
    }
    v.push(g);

    // Z74: utf8proc nur noch am PC, als Gegenprobe zu den Unicode-Tabellen
    // von QuickJS (295 KB weniger im Abbild)
    if !board {
        let mut g = Gruppe::neu("netsurf_utf8proc", Modus::Voll);
        g.p(bib("libutf8proc").join("include/libutf8proc")).standard().d("UTF8PROC_STATIC", None);
        g.f(bib("libutf8proc").join("src/utf8proc.c"));
        g.proben.push(c("probe_unicode.c"));
        v.push(g);
    }

    // NetSurf-Kern: S_COMMON + S_IMAGE + S_BROWSER der Upstream-Makefiles,
    // kein curl, JavaScript über QuickJS (c/js_quickjs.c), Bilder BMP/ICO/GIF,
    // JPEG/PNG über den Dekoder des Systems (c/bild.c, B8)
    let ns = bib("netsurf");
    let mut g = Gruppe::neu("netsurf_kern", Modus::Voll);
    g.p(&inc).p(&ns).p(ns.join("include")).p(ns.join("content/handlers"));
    for n in ["libwapcaplet", "libparserutils", "libhubbub", "libcss", "libdom", "libnsutils", "libnsbmp", "libnsgif"] {
        g.p(bib(n).join("include"));
    }
    g.p(&zlib).p(ns.join("frontends")).p(&qjs).p(aus);
    g.standard();
    for d in ["WITH_BMP", "WITH_GIF", "WITH_JPEG", "WITH_PNG", "WITH_NS_SVG", "WITH_UTF8PROC", "nsframebuffer"] {
        g.d(d, None);
    }
    g.d("NETSURF_HOMEPAGE", Some("\"about:welcome\"")).d("NETSURF_LOG_LEVEL", Some("WARNING"));
    g.d("NETSURF_BUILTIN_LOG_FILTER", Some("\"(level:WARNING || cat:jserrors)\""));
    g.d("NETSURF_BUILTIN_VERBOSE_FILTER", Some("\"(level:VERBOSE || cat:jserrors)\""));
    for (dir, dateien) in KERN {
        for f in dateien.split_whitespace() {
            // Y1: hlcache.c räumt verlassene, noch ladende HTML-Seiten auf
            if *dir == "content" && f == "hlcache.c" {
                g.f(hlcache_kopie(q, aus));
                continue;
            }
            // Q3: script.c als geprüfte Kopie (ES-Module überspringen)
            if *dir == "content/handlers/html" && f == "script.c" {
                g.f(script_kopie(q, aus));
                continue;
            }
            // Q3: CSS-Text vorbereiten (c/css_vorbereitung.c)
            if *dir == "content/handlers/css" && f == "css.c" {
                g.f(css_inhalt_kopie(q, aus));
                continue;
            }
            // `media` an <link> und <style> mit dem Design des Systems
            if *dir == "content/handlers/html" && f == "css.c" {
                g.f(html_css_kopie(q, aus));
                continue;
            }
            // `gap`, `justify-content`, Raster (c/raster.c)
            if *dir == "content/handlers/html" && f == "layout_flex.c" {
                g.f(layout_flex_kopie(q, aus));
                continue;
            }
            // Dateinamen sind UTF-8
            if f == "dirlist.c" {
                g.f(kopie_mit(q, aus, "content/fetchers/file/dirlist.c", f, &[("#include \"dirlist.h\"\n", "#include \"content/fetchers/file/dirlist.h\"\n"), ("\t\t\"<head>\\n\"\n", "\t\t\"<head>\\n<meta charset=utf-8>\\n\"\n")]));
                continue;
            }
            // Fertig geladenes Bild in einem Kasten mit `float`, den ein Skript
            // gerade neu aufbaute: Er hat noch keinen Platz im Seitenaufbau
            if f == "box_inspect.c" {
                g.f(kopie_mit(q, aus, "content/handlers/html/box_inspect.c", f, &[("\t\tif (box_is_float(box)) {\n\t\t\tassert(box->float_container);\n", "\t\tif (box_is_float(box) && box->float_container) {\n")]));
                continue;
            }
            if *dir == "content/handlers/html" && f == "layout.c" {
                g.f(layout_kopie(q, aus));
                continue;
            }
            // „50% - 8px“ als Breite einer Zelle: nur die Prozente
            if *dir == "content/handlers/html" && f == "table.c" {
                g.f(kopie_mit(
                    q,
                    aus,
                    "content/handlers/html/table.c",
                    f,
                    &[
                        ("#include \"html/table.h\"\n", "#include \"html/table.h\"\n#include \"ns_raster.h\"\n"),
                        ("\t\t\t\t\tcol[i].width = FIXTOINT(value);\n\t\t\t\t\tif (col[i].width < 0)\n", "\t\t\t\t\tcol[i].width = ns_prozent(value, 100, false);\n\t\t\t\t\tif (col[i].width < 0)\n"),
                        ("\t\t\t\t\tint width = (FIXTOFLT(value) -\n", "\t\t\t\t\tint width = (ns_prozent(value, 100, false) -\n"),
                    ],
                ));
                continue;
            }
            if *dir == "content/handlers/html" && f == "box_construct.c" {
                g.f(box_construct_kopie(q, aus));
                continue;
            }
            if *dir == "utils" && f == "corestrings.c" {
                g.f(kernworte_kopie(q, aus));
                continue;
            }
            // Z74: internationale Domains ohne utf8proc
            if *dir == "utils" && f == "idna.c" {
                g.f(idna_kopie(q, aus));
                continue;
            }
            if *dir == "content/handlers/css" && f == "select.c" {
                g.f(css_select_kopie(q, aus));
                continue;
            }
            // `width` und `height` von `<svg>` (c/svg.c)
            if *dir == "content/handlers/css" && f == "hints.c" {
                g.f(css_hints_kopie(q, aus));
                continue;
            }
            if *dir == "desktop" && f == "browser_window.c" {
                g.f(browser_window_kopie(q, aus));
                continue;
            }
            if *dir == "desktop" && f == "browser_history.c" {
                g.f(verlauf_kopie(q, aus));
                continue;
            }
            if *dir == "desktop" && f == "hotlist.c" {
                g.f(lesezeichen_kopie(q, aus));
                continue;
            }
            // Startseite (c/lesezeichen.c)
            if *dir == "content/fetchers/about" && f == "about.c" {
                g.f(about_kopie(q, aus));
                continue;
            }
            // H6: Rollt unter dem Finger etwas in der Seite für sich?
            if *dir == "desktop" && f == "scrollbar.c" {
                g.f(rollbalken_kopie(q, aus));
                continue;
            }
            // Y1: Bildzwischenspeicher mit fester Obergrenze
            if *dir == "content/handlers/image" && f == "image_cache.c" {
                g.f(image_cache_kopie(q, aus));
                continue;
            }
            if *dir == "content/handlers/image" && f == "image.c" {
                g.f(image_kopie(q, aus));
                continue;
            }
            // Y1: Bilder spät laden (loading="lazy") und nicht bei knappem
            // Speicher (c/spaet.c)
            if *dir == "content/handlers/html" && matches!(f, "box_special.c" | "redraw.c" | "redraw_border.c" | "object.c" | "dom_event.c") {
                g.f(spaet_kopie(q, aus, f));
                continue;
            }
            g.f(ns.join(dir).join(f));
        }
    }
    // NS_JS_WIE_BOARD=1 (PC): JS-Grenzen wie am Board, um Fehler dort am PC
    // nachzustellen
    println!("cargo:rerun-if-env-changed=NS_JS_WIE_BOARD");
    if board || std::env::var("NS_JS_WIE_BOARD").is_ok_and(|v| v == "1") {
        // Board: JS-Laufzeit im 10-MB-Heap des Programms, Stapel 384 KB.
        // Vorher feste 2 MB: ein JS-lastiger erster Versuch (Wikipedia/
        // MediaWiki) durfte den Heap nicht so füllen, dass die Seite danach
        // ohne JS nicht mehr passt (gemessen 22.11.: feste 4 MB → Heap voll
        // beim Neuladen). Q3 (25.11.): JS bis 6 MB, aber nie in die letzten
        // 3 MB des Heaps (NS_JS_RESERVE, c/js_quickjs.c) – eine kleine Seite
        // mit grossem Skript (OpenStreetMap: 1,5 MB Quelltext bei 2,7 MB
        // Heap) bekommt mehr, eine volle Seite nicht mehr als vorher.
        g.d("NS_JS_SPEICHER", Some("(6u*1024u*1024u)"))
            .d("NS_JS_RESERVE", Some("(3u*1024u*1024u)"))
            .d("NS_JS_STAPEL", Some("(192u*1024u)"));
        // B8: Bitmaps liegen im Heap des Browsers – je Bild höchstens 1 MB
        // (256 K Bildpunkte), grössere werden verkleinert
        g.d("NS_BILD_MAX_BITMAP", Some("(256u*1024u)"));
        // Y1: dekodierte Bilder zusammen höchstens 2 MB (vorher nur die
        // Hintergrund-Aufräumung alle 10 s: 20min.ch füllte den Heap)
        g.d("NS_BILD_CACHE", Some("(2u*1024u*1024u)"));
    }
    g.f(c("iconv.c")).f(c("css_vorbereitung.c")).f(c("js_quickjs.c")).f(c("neu_layout.c")).f(c("eingabe.c")).f(c("ohne_js.c")).f(c("lesezeichen.c")).f(c("touch.c")).f(c("bild.c")).f(c("ablage.c")).f(c("spaet.c")).f(c("raster.c")).f(c("erzeugt.c")).f(c("svg.c"));
    // html.c als geprüfte Kopie: Seiten auf der Liste „ohne JavaScript“
    // (c/ohne_js.c) laden ohne Skripte
    g.f(html_kopie(q, aus));
    // llcache.c als geprüfte Kopie: Grösse des Zwischenspeichers nach jedem
    // Aufräumen messbar (B3)
    g.f(llcache_kopie(q, aus));
    // urldb.c als Kopie (B7, Cookie-Fix in urldb.c, siehe urldb_kopie)
    g.f(urldb_kopie(q, aus));
    // box_textarea.c und interaction.c als Kopien, c/formular.c (B7:
    // Formular-Ereignisse input/submit, abgebrochener Klick)
    g.f(box_textarea_kopie(q, aus)).f(interaction_kopie(q, aus)).f(form_kopie(q, aus)).f(c("formular.c"));
    g.proben.push(c("probe_kern.c"));
    // B2: content/fetch.c mit WITH_CURL (ruft fetch_curl_register, das
    // c/abruf.c bereitstellt) – nur diese Datei, utils/time.c bliebe sonst
    // bei curl_getdate; gleiche Einstellungen wie der Kern
    let mut a = Gruppe::neu("netsurf_abruf", Modus::Voll);
    a.pfade = g.pfade.clone();
    a.defines = g.defines.clone();
    a.d("WITH_CURL", None);
    // Y2 (Messbuild am Board): HTML-Grenze vorgeben
    println!("cargo:rerun-if-env-changed=ESP32OS_NS_HTML_MAX");
    let html_max = std::env::var("ESP32OS_NS_HTML_MAX").ok().filter(|v| v.chars().all(|z| z.is_ascii_digit()) && !v.is_empty()).map(|v| format!("({v}u)"));
    if let Some(v) = &html_max {
        a.d("NS_HTML_MAX_STANDARD", Some(v.as_str()));
    }
    a.f(ns.join("content/fetch.c")).f(c("abruf.c"));
    v.push(g);
    v.push(a);
    // Transport: am Board esp_http_client (ausserhalb des Neustart-Abschnitts,
    // netsurf.lf), am PC http über Winsock zum Prüfserver (ohne
    // ns_programm.h: eigener Speicher der C-Laufzeit)
    if board {
        let mut t = Gruppe::neu("netsurf_transport", Modus::Voll);
        t.msvc_compat = false;
        t.p(&zlib).f(c("transport_esp.c")).f(c("entpacken.c"));
        v.push(t);
    } else {
        let mut t = Gruppe::neu("netsurf_transport", Modus::Ohne);
        t.msvc_compat = false;
        t.p(&zlib).f(c("transport_pc.c")).f(c("entpacken.c"));
        // (Test: Zertifikatsrechnung der Firmware)
        t.f(hier.join("../firmware/komponenten/esp32os/p384.c"));
        v.push(t);
    }

    // Framebuffer-Frontend (S_FRONTEND, fbtk, interne Schrift; Bilder und
    // Schrift erzeugt das Holskript). `main` heisst netsurf_fb_main.
    let fe = ns.join("frontends/framebuffer");
    let erzeugt = q.join("erzeugt");
    let mut g = Gruppe::neu("netsurf_fb", Modus::Voll);
    g.p(&inc).p(&ns).p(ns.join("include")).p(ns.join("content/handlers")).p(ns.join("frontends"));
    for n in ["libwapcaplet", "libparserutils", "libhubbub", "libcss", "libdom", "libnsutils", "libnsfb"] {
        g.p(bib(n).join("include"));
    }
    g.p(&erzeugt).p(bib("libnsfb").join("src")).standard();
    g.d("nsframebuffer", None).d("small", None).d("main", Some("netsurf_fb_main"));
    g.d("NETSURF_LOG_LEVEL", Some("WARNING")).d("NETSURF_HOMEPAGE", Some("\"about:welcome\""));
    // Ressourcen: am Board aus dem Firmware-Abbild über das schreibgeschützte
    // Dateisystem /nsres (firmware/komponenten/esp32os/eingebettet.c), in
    // den PC-Tests über Umgebungsvariablen (je Eintrag expandiert, ':' trennt)
    if board {
        g.d("NETSURF_FB_RESPATH", Some("\"/nsres/\""));
        // B3: Zwischenspeicher (llcache) 2 MB statt 12 MB – NetSurfs
        // Untergrenze; davon 25 % für Bilder. Der Browser hat 10 MB Heap.
        g.d("NS_SPEICHER_CACHE", Some("(2*1024*1024)"));
    } else {
        g.d("NETSURF_FB_RESPATH", Some("\"${NETSURF_RES3}:${NETSURF_RES1}:${NETSURF_RES2}\""));
    }
    g.d("NETSURF_FB_FONTPATH", Some("\"/nsres/\""));
    for (n, w) in [
        ("SANS_SERIF", "DejaVuSans.ttf"),
        ("SANS_SERIF_BOLD", "DejaVuSans-Bold.ttf"),
        ("SANS_SERIF_ITALIC", "DejaVuSans-Oblique.ttf"),
        ("SANS_SERIF_ITALIC_BOLD", "DejaVuSans-BoldOblique.ttf"),
        ("SERIF", "DejaVuSerif.ttf"),
        ("SERIF_BOLD", "DejaVuSerif-Bold.ttf"),
        ("MONOSPACE", "DejaVuSansMono.ttf"),
        ("MONOSPACE_BOLD", "DejaVuSansMono-Bold.ttf"),
        ("CURSIVE", "Comic_Sans_MS.ttf"),
        ("FANTASY", "Impact.ttf"),
    ] {
        let w = format!("\"{w}\"");
        g.d(&format!("NETSURF_FB_FONT_{n}"), Some(&w));
    }
    // gui.c als geprüfte Kopie (Suche aus der Adressleiste, Suchanbieter)
    g.f(gui_kopie(q, aus));
    for f in "bitmap.c fetch.c findfile.c corewindow.c local_history.c clipboard.c".split_whitespace() {
        g.f(fe.join(f));
    }
    // Z83: Schrift und Bedienelemente der Oberfläche
    g.p(hier.join("c"));
    g.f(framebuffer_kopie(q, aus)).f(schrift_kopie(q, aus)).f(rollen_kopie(q, aus)).f(c("aussehen.c")).f(c("nativ.c")).f(c("ecken.c"));
    // schedule.c als geprüfte Kopie (BR2: calloc ohne Prüfung)
    g.f(schedule_kopie(q, aus));
    // fbtk.c als geprüfte Kopie (B6: Schreibmarke → Bildschirmtastatur);
    // sie bindet widget.h aus dem fbtk-Ordner ein
    g.p(fe.join("fbtk"));
    g.f(fbtk_kopie(q, aus));
    // B8: Tabs (braucht die Frontend-Kopfdateien)
    g.f(c("tabs.c")).f(c("adressfeld.c")).f(c("design.c")).f(c("download.c"));
    // Q2.4: Meldungsleiste oben im Browser (lädt, abgeschnitten, ohne JS, Fehler)
    g.f(c("meldung.c"));
    // event.c und text.c als geprüfte Kopien (B8: Zeichen der
    // Bildschirmtastatur als Unicode, Textfeld in UTF-8)
    g.f(event_kopie(q, aus)).f(text_kopie(q, aus));
    // bitmap.c als geprüfte Kopie (Z27: Symbole mittig in höheren Knöpfen)
    g.f(fbtk_bild_kopie(q, aus));
    // user.c und window.c ebenso (voller Speicher: nichts anlegen)
    g.f(kopie_mit(
        q,
        aus,
        "frontends/framebuffer/fbtk/user.c",
        "fbtk_user.c",
        &[("\tneww->u.user.pw = pw;\n", "\tif (neww == NULL)\n\t\treturn NULL;\n\tneww->u.user.pw = pw;\n")],
    ));
    g.f(kopie_mit(q, aus, "frontends/framebuffer/fbtk/window.c", "fbtk_window.c", &[("\n\tneww->bg = bg;\n", "\tif (neww == NULL)\n\t\treturn NULL;\n\tneww->bg = bg;\n")]));
    for f in "fill.c osk.c".split_whitespace() {
        g.f(fe.join("fbtk").join(f));
    }
    g.f(c("getopt.c"));
    let mut erz: Vec<PathBuf> =
        std::fs::read_dir(&erzeugt).expect("erzeugt").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "c") && !p.ends_with("font-ns-sans.c")).filter(|p| !LEERE_BILDER.iter().any(|b| p.ends_with(format!("image-{b}.c")))).collect();
    erz.sort();
    g.f(leere_bilder(aus));
    for f in erz {
        g.f(f);
    }
    // Fläche „esp32os“ (Kern-Fenster) und Einstieg des Programms: nur 32 Bit
    if board || ziel_32() {
        g.f(c("flaeche_esp32os.c"));
    }
    g.proben.push(c("probe_lauf.c"));
    v.push(g);
    v
}

fn ziel_32() -> bool {
    std::env::var("CARGO_CFG_TARGET_POINTER_WIDTH").as_deref() == Ok("32")
}

fn main() {
    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-changed=compat");
    println!("cargo:rerun-if-changed=js");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("espidf") {
        // Am Board baut ESP-IDF (firmware/komponenten/netsurf) nach der
        // CMake-Liste, die der PC-Bau schreibt; hier nur die Ressourcen
        ressourcen_liste(&quellen());
        return;
    }
    let q = quellen();
    let aus = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    // Erzeugte Köpfe: Hubbub-Anbindung von libdom (upstream nach dem
    // Installieren unter <dom/bindings/hubbub/…>) und der JS-Vorspann
    let hb = aus.join("include/dom/bindings/hubbub");
    std::fs::create_dir_all(&hb).expect("Ordner");
    for h in ["parser.h", "errors.h"] {
        std::fs::copy(q.join("libdom/bindings/hubbub").join(h), hb.join(h)).expect("Kopie");
    }
    vorspann_erzeugen(&aus.join("vorspann.h"));

    // Für das Board: dieselben Gruppen als CMake-Liste (mit eigenen
    // erzeugten Köpfen neben der Liste)
    board_liste(&q);
    // The PC tests only run on Windows. Elsewhere the board build just needs
    // the list: `NETSURF_LIST_ONLY=1 cargo build -p netsurf`
    println!("cargo:rerun-if-env-changed=NETSURF_LIST_ONLY");
    if std::env::var_os("NETSURF_LIST_ONLY").is_some() {
        ressourcen_liste(&q);
        return;
    }

    // 32 Bit (i686-PC-Tests): NetSurf als ESP32-OS-Programm
    let programm = ziel_32();
    for g in gruppen(&q, &aus, false) {
        let mut b = cc::Build::new();
        b.compiler("C:/Program Files/LLVM/bin/clang-cl.exe");
        b.flag("-Wno-everything").flag("/O2");
        // POSIX-Kleinigkeiten für die MSVC-Laufzeit (nur NetSurf-Quellen),
        // dann gemeinsame Köpfe (auch am Board)
        if g.msvc_compat {
            b.include("compat");
        }
        b.include("compat/gemeinsam");
        for p in &g.pfade {
            b.include(p);
        }
        for (n, w) in &g.defines {
            b.define(n, w.as_deref());
        }
        if g.msvc_compat {
            b.flag("/FIesp32os_compat.h");
        }
        if programm {
            match g.modus {
                Modus::Voll => {
                    b.flag("/FIns_programm.h");
                }
                Modus::Abschnitt => {
                    b.flag("/FIns_abschnitt.h");
                }
                Modus::Ohne => {}
            }
        }
        for f in g.dateien.iter().chain(&g.proben) {
            b.file(f);
        }
        b.compile(g.name);
    }
    if programm {
        // ohne ns_programm.h: die Sicherung liegt ausserhalb des Abschnitts
        let mut d = cc::Build::new();
        d.compiler("C:/Program Files/LLVM/bin/clang-cl.exe");
        d.flag("-Wno-everything").flag("/O2").file("c/programm_daten.c");
        d.compile("netsurf_programm");
    }
    // Transport der PC-Tests (c/transport_pc.c)
    println!("cargo:rustc-link-lib=ws2_32");
}

/// Ressourcen fürs Board (CSS, Messages de/en, Willkommensseiten, Symbole)
/// als `OUT_DIR/ressourcen.rs`: `DATEIEN`, eine Tabelle im Format von
/// firmware/komponenten/esp32os/eingebettet.c (Name, Zeiger, Länge) mit den
/// eingebetteten Inhalten; das Programm meldet sie als /nsres an. Texte
/// liegen gepackt im Abbild (Z136: 102 KB weniger); beim Öffnen entpackt sie
/// eingebettet.c.
fn ressourcen_liste(q: &Path) {
    let res = q.join("netsurf/frontends/framebuffer/res");
    let mut liste: Vec<(String, PathBuf)> = Vec::new();
    for f in ["adblock.css", "credits.html", "favicon.png", "licence.html", "netsurf.png", "quirks.css"] {
        liste.push((f.into(), res.join(f)));
    }
    // Meldungen; auf den Fehlerseiten fehlt NetSurf das Deutsche, und die
    // englischen Sätze gehen kürzer (Z83)
    let texte = [
        ("de", "Backtoprevious", "Zurück"),
        ("de", "TryAgain", "Nochmals"),
        ("de", "FetchErrorTitle", "Seite nicht erreichbar"),
        ("de", "FetchErrorDescription", "Keine Verbindung zu %s"),
        ("de", "BadRedirect", "Die Seite leitet immer wieder auf eine andere weiter."),
        ("de", "BadURL", "Diese Adresse ist nicht gültig."),
        ("de", "Form_Drop", "Hier nicht möglich"),
        ("de", "FetchFailedToFinish", "Der Abruf wurde nicht fertig"),
        ("de", "NoMemory", "Dafür reicht der Speicher nicht."),
        ("de", "LoginTitle", "Anmelden"),
        ("de", "LoginDescription", "%s (%s) verlangt einen Namen und ein Passwort."),
        ("de", "LoginAgain", "%s (%s): Name oder Passwort ist falsch."),
        ("de", "Login", "Anmelden"),
        ("de", "Cancel", "Abbrechen"),
        ("en", "LoginTitle", "Sign in"),
        ("en", "LoginDescription", "%s (%s) asks for a name and a password."),
        ("en", "LoginAgain", "%s (%s): The name or password is wrong."),
        ("en", "Login", "Sign in"),
        ("en", "FetchErrorTitle", "Page not available"),
        ("en", "NoMemory", "There is not enough memory for this."),
        ("en", "FetchErrorDescription", "No connection to %s"),
        ("en", "BadRedirect", "The page keeps redirecting to another one."),
        ("en", "BadURL", "This address is not valid."),
        ("en", "Form_Drop", "Not available here"),
        ("en", "FetchFailedToFinish", "The request did not finish"),
    ];
    let aus = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    for s in ["de", "en"] {
        let quelle = q.join("erzeugt/res").join(s).join("Messages");
        println!("cargo:rerun-if-changed={}", quelle.display());
        let mut t = std::fs::read_to_string(&quelle).expect("Messages").replace("\r\n", "\n");
        for (_, name, text) in texte.iter().filter(|x| x.0 == s) {
            let zeile = t.lines().find(|z| z.split_once(':').is_some_and(|(n, _)| n == *name)).unwrap_or_else(|| panic!("Messages {s}: {name}")).to_string();
            t = t.replacen(&format!("\n{zeile}\n"), &format!("\n{name}:{text}\n"), 1);
        }
        let ziel = aus.join(format!("Messages_{s}"));
        std::fs::write(&ziel, t).expect("Messages");
        liste.push((format!("{s}/Messages"), ziel));
    }
    // eigene Ressourcen (netsurf/res): Suchanbieter, Stil der eigenen Seiten,
    // Vorgaben für alle Seiten
    let eigen = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join("res");
    println!("cargo:rerun-if-changed={}", eigen.display());
    for f in ["SearchEngines", "default.css", "internal.css", "user.css"] {
        liste.push((f.into(), eigen.join(f)));
    }
    let icons = q.join("netsurf/resources/icons");
    let mut png: Vec<PathBuf> =
        std::fs::read_dir(&icons).expect("resources/icons").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect();
    png.sort();
    for p in png {
        let n = p.file_name().expect("Name").to_string_lossy().into_owned();
        liste.push((format!("icons/{n}"), p));
    }
    let mut t = String::from(
        "// Erzeugt von build.rs (ressourcen_liste).\n\
         /// Eintrag wie `struct eingebettet` in eingebettet.c.\n\
         #[repr(C)]\n\
         pub struct Datei {\n    pub name: *const core::ffi::c_char,\n    pub daten: *const u8,\n    pub laenge: usize,\n    /// 0 = liegt unverändert im Abbild\n    pub gepackt: usize,\n}\n\
         // SAFETY: zeigt nur auf unveränderliche Daten des Abbilds.\n\
         unsafe impl Sync for Datei {}\n",
    );
    // je Datei eine Konstante (einmal eingebettet), dann die Tabelle
    let aus = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let mut laengen = Vec::new();
    for (i, (_, quelle)) in liste.iter().enumerate() {
        println!("cargo:rerun-if-changed={}", quelle.display());
        let roh = std::fs::read(quelle).unwrap_or_else(|e| panic!("Ressource {}: {e}", quelle.display()));
        // PNG ist schon gepackt; der Rest nur, wenn es sich lohnt
        let z = miniz_oxide::deflate::compress_to_vec(&roh, 10);
        if z.len() * 10 < roh.len() * 9 {
            std::fs::write(aus.join(format!("res{i}.z")), &z).expect("res.z");
            t.push_str(&format!("const D{i}: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/res{i}.z\"));\n"));
            laengen.push((roh.len(), z.len()));
            continue;
        }
        laengen.push((roh.len(), 0));
        t.push_str(&format!("const D{i}: &[u8] = include_bytes!({:?});\n", quelle.to_string_lossy().replace('\\', "/")));
    }
    t.push_str(&format!("pub static DATEIEN: [Datei; {}] = [\n", liste.len()));
    for (i, (ziel, _)) in liste.iter().enumerate() {
        let (laenge, gepackt) = laengen[i];
        t.push_str(&format!("    Datei {{ name: c{ziel:?}.as_ptr(), daten: D{i}.as_ptr(), laenge: {laenge}, gepackt: {gepackt} }},\n"));
    }
    t.push_str("];\n");
    std::fs::write(aus.join("ressourcen.rs"), t).expect("ressourcen.rs");
}

/// `frontends/framebuffer/gui.c` als geprüfte Kopie in `ziel` (B2):
/// - die Adressleiste deutet Eingaben über `ns_eingabe_zu_url` (c/eingabe.c):
///   Adresse oder – bei Wörtern – Suche beim eingestellten Anbieter;
/// - nach `netsurf_init` die Suchanbieter aus der Ressource `SearchEngines`
///   (eigene Liste in netsurf/res, DuckDuckGo-HTML zuerst).
/// Jede Ersetzung prüft den Originaltext; das Original bleibt unverändert.
fn gui_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("netsurf/frontends/framebuffer/gui.c");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).expect("gui.c").replace("\r\n", "\n");
    for (alt, neu) in [
        (
            "#include \"framebuffer/local_history.h\"\n",
            "#include \"framebuffer/local_history.h\"\n#include \"desktop/searchweb.h\"\n\
             /* ESP32-OS (B2): Eingabe der Adressleiste → Adresse oder Suche */\n\
             nserror ns_eingabe_zu_url(const char *text, struct nsurl **url);\n\
             /* ESP32-OS (B4): Verlauf und Lesezeichen speichern (gui_quit) */\n\
             void ns_daten_ende(void);\n\
             /* ESP32-OS: Schritte beim Beenden mit Zeit (c/flaeche_esp32os.c) */\n\
             void ns_ende_schritt(const char *was);\n\
             void ns_programm_fertig(void); /* src/lib.rs */\n\
             /* ESP32-OS (B5): Touch-Scrollen und Pinch-Zoom (c/touch.c) */\n\
             int ns_touch_scroll_nehmen(void);\n\
             int ns_touch_quer_nehmen(void);\n\
             bool ns_touch_zoom_nehmen(double *faktor);\n\
             void ns_touch_zoom_neu(void);\n\
             /* ESP32-OS (B8): Zwischenablage des Systems (c/ablage.c) */\n\
             extern struct gui_clipboard_table ns_ablage_tabelle;\n\
             void ns_markiertes_kopieren(struct gui_window *gw, struct browser_window *bw);\n\
             /* ESP32-OS (B8): Tabs (c/tabs.c) */\n\
             void ns_tab_stern_setzen(struct gui_window *gw, fbtk_widget_t *knopf);\n\
             void ns_merken_knopf_neu(void);\n\
             bool ns_js_verlauf(struct browser_window *bw, int n, bool gehen); /* c/js_quickjs.c */\n\
             struct gui_window *ns_tab_aktiv(void);\n\
             struct browser_window *ns_tab_bw(void);\n\
             void ns_tab_neu(struct gui_window *gw);\n\
             int ns_tab_voll(void);\n\
             void ns_cookies_speichern(void);\n\
             void ns_tab_weg(struct gui_window *gw);\n\
             int ns_tabs_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi);\n\
             /* ESP32-OS (Z83): Schrift und Bedienelemente (c/aussehen.c) */\n\
             #include \"aussehen.h\"\n\
             void ns_meldung_kurz(struct gui_window *gw, const char *text);\n\
             /* ESP32-OS: helles und dunkles Design (c/design.c) */\n\
             void ns_design_geladen(struct gui_window *gw);\n\
             #define NS_X(b) ((xdir == 1) ? xpos : xpos - (b))\n\
             /* ESP32-OS (B8-Review): beim Schliessen eines Tabs geplante Aufrufe streichen */\n\
             static void throbber_advance(void *pw);\n\
             void ns_ohne_js_fenster_weg(struct browser_window *bw);\n\
             /* ESP32-OS (B8): Downloads (c/download.c) */\n\
             extern struct gui_download_table ns_download_tabelle;\n",
        ),
        // B8: Tabs – NetSurfs Knopf „Fenster schliessen“ (das Fenster hat
        // einen eigenen) wird zum Knopf mit der Tab-Liste (c/tabs.c)
        (
            "\t\t\twidget = fbtk_create_button(toolbar,\n\t\t\t\t\t\t    (xdir == 1)?xpos : \n\t\t\t\t\t\t     xpos - stop_image_g.width,\n\t\t\t\t\t\t    padding,\n\t\t\t\t\t\t    stop_image_g.width,\n\t\t\t\t\t\t    -padding,\n\t\t\t\t\t\t    frame_col,\n\t\t\t\t\t\t    &stop_image_g,\n\t\t\t\t\t\t    fb_close_click,\n\t\t\t\t\t\t    gw->bw);\n\t\t\tgw->close = widget;\n",
            "\t\t\t/* ESP32-OS (B8): Zahl der Tabs, öffnet ihre Liste (c/tabs.c) */\n\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_TABS, NS_Z_KEINS, NULL, 0, ns_tabs_klick, gw, gw);\n\t\t\tgw->close = widget;\n",
        ),
        (
            "\t\t\twidget = gw->close;\n\t\t\tx = (xdir == 1) ? xpos : xpos - stop_image_g.width;\n\t\t\ty = padding;\n\t\t\tw = stop_image_g.width;\n",
            "\t\t\twidget = gw->close;\n\t\t\tx = (xdir == 1) ? xpos : xpos - NS_KNOPF_BREITE;\n\t\t\ty = padding;\n\t\t\tw = NS_KNOPF_BREITE;\n",
        ),
        // Z24: Tab-Grenze für jedes neue Fenster (c/tabs.c ns_tab_voll);
        // das erste Fenster entsteht immer
        (
            "\tgw = calloc(1, sizeof(struct gui_window));\n\n\tif (gw == NULL)\n\t\treturn NULL;\n",
            "\t/* ESP32-OS (Z24): höchstens 5 Tabs, auch für target=_blank/window.open */\n\
             \tif (ns_tab_voll())\n\t\treturn NULL;\n\t/* Ein Tab entsteht ganz oder gar nicht: Platz für alle Bedienelemente */\n\t{\n\t\tvoid *volatile platz = malloc(24576);\n\t\tif (platz == NULL)\n\t\t\treturn NULL;\n\t\tfree(platz);\n\t}\n\n\
             \tgw = calloc(1, sizeof(struct gui_window));\n\n\tif (gw == NULL)\n\t\treturn NULL;\n",
        ),
        (
            "\t/* Add it to the window list */\n\tgui_window_add_to_window_list(gw);\n",
            "\t/* Add it to the window list */\n\tgui_window_add_to_window_list(gw);\n\
             \t/* ESP32-OS (B8): neues Fenster = neuer, aktiver Tab */\n\tns_tab_neu(gw);\n",
        ),
        (
            "\tfbtk_destroy_widget(gw->window);\n\n\tfree(gw);\n",
            "\t/* ESP32-OS (B8-Review): geplante Aufrufe mit diesem Fenster\n\
             \t * streichen – der Throbber läuft weiter, wenn ein ladender Tab\n\
             \t * geschlossen wird; Rückfallebene ohne JS (c/ohne_js.c) */\n\
             \tframebuffer_schedule(-1, throbber_advance, gw);\n\
             \tns_ohne_js_fenster_weg(gw->bw);\n\
             \tfbtk_destroy_widget(gw->window);\n\
             \t/* ESP32-OS (B8): anderen Tab zeigen */\n\tns_tab_weg(gw);\n\n\tfree(gw);\n",
        ),
        // B5 (Board): Messung Planer (Zeitgeber, Skripte, Layout)
        ("\t\ttimeout = schedule_run();\n", "\t\tNS_MESS(ns_mess_planer_us, timeout = schedule_run());\n"),
        // B8: Downloads in den Download-Ordner (c/download.c)
        ("\t\t.layout = framebuffer_layout_table,\n\t};\n", "\t\t.layout = framebuffer_layout_table,\n\t\t.download = &ns_download_tabelle,\n\t};\n"),
        // B8: Zwischenablage des Systems statt der eigenen von framebuffer/
        ("\t\t.clipboard = framebuffer_clipboard_table,\n", "\t\t.clipboard = &ns_ablage_tabelle,\n"),
        // B8: Markieren per Touch (Halten, dann Ziehen) kopiert den Text gleich
        // – die Bildschirmtastatur hat keine Strg-Taste
        (
            "\t\t\t\t/* Tell core */\n\t\t\t\tbrowser_window_mouse_track(gw->bw, 0, x, y);\n\t\t\t\tbreak;\n\t\t\t}\n\
             \t\t\t/* This is a click;\n\t\t\t * clear PRESSED state and pass to core */\n\
             \t\t\tgui_drag.state = GUI_DRAG_NONE;\n\t\t\tmouse = BROWSER_MOUSE_CLICK_1;\n",
            "\t\t\t\t/* Tell core */\n\t\t\t\tbrowser_window_mouse_track(gw->bw, 0, x, y);\n\
             \t\t\t\tns_markiertes_kopieren(gw, gw->bw);\n\
             \t\t\t\tbreak;\n\t\t\t}\n\
             \t\t\t/* This is a click;\n\t\t\t * clear PRESSED state and pass to core */\n\
             \t\t\tgui_drag.state = GUI_DRAG_NONE;\n\t\t\tmouse = BROWSER_MOUSE_CLICK_1;\n",
        ),
        // Länger halten markiert ein Wort (interaction.c)
        (
            "\t\t\tbrowser_window_mouse_click(gw->bw, mouse, x, y);\n\t\t}\n\n\t\tlast_click.time = time_now;\n",
            "\t\t\tbrowser_window_mouse_click(gw->bw, mouse, x, y);\n\t\t\tif (mouse & BROWSER_MOUSE_CLICK_2)\n\
             \t\t\t\tns_markiertes_kopieren(gw, gw->bw);\n\t\t}\n\n\t\tlast_click.time = time_now;\n",
        ),
        ("\terror = nsurl_create(text, &url);\n", "\terror = ns_eingabe_zu_url(text, &url);\n"),
        // Adressfeld (c/adressfeld.c)
        (
            "\t} else {\n\t\tbrowser_window_navigate(bw, url, NULL, BW_NAVIGATE_HISTORY,\n",
            "\t} else {\n\t\tns_adresse_fertig();\n\t\tbrowser_window_navigate(bw, url, NULL, BW_NAVIGATE_HISTORY,\n",
        ),
        ("\t\t\t\tgw->url = widget; /* keep reference */\n", "\t\t\t\tgw->url = widget; /* keep reference */\n\t\t\t\tns_adresse_anlegen(widget);\n"),
        // B5: Wischen scrollt um den Fingerweg (gesammelte Pixel aus
        // c/touch.c), ein echtes Mausrad weiter um 100
        (
            "\t\tcase NSFB_KEY_MOUSE_4:\n\t\t\t/* scroll up */\n\t\t\tif (browser_window_scroll_at_point(gw->bw,\n\t\t\t\t\t\t\t   x, y,\n\t\t\t\t\t\t\t   0, -100) == false)\n\t\t\t\twidget_scroll_y(gw, -100, false);\n\t\t\tbreak;\n\n\t\tcase NSFB_KEY_MOUSE_5:\n\t\t\t/* scroll down */\n\t\t\tif (browser_window_scroll_at_point(gw->bw,\n\t\t\t\t\t\t\t   x, y,\n\t\t\t\t\t\t\t   0, 100) == false)\n\t\t\t\twidget_scroll_y(gw, 100, false);\n\t\t\tbreak;\n",
            "\t\tcase NSFB_KEY_MOUSE_4:\n\t\tcase NSFB_KEY_MOUSE_5: {\n\
             \t\t\t/* ESP32-OS (B5): Fingerweg aus c/touch.c, sonst Mausrad */\n\
             \t\t\tint d = ns_touch_scroll_nehmen();\n\
             \t\t\tif (d == 0)\n\
             \t\t\t\td = cbi->event->value.keycode == NSFB_KEY_MOUSE_4 ? -100 : 100;\n\
             \t\t\t/* Innerhalb einer Wischbewegung (Schritte weniger als 300 ms\n\
             \t\t\t * auseinander) bleibt das Ziel: hat der erste Schritt die\n\
             \t\t\t * Seite gescrollt, scrollen die weiteren sie direkt – die\n\
             \t\t\t * Suche nach einem scrollbaren Bereich unter dem Finger geht\n\
             \t\t\t * durch den ganzen Box-Baum (Wikipedia am Board: ~40 ms) */\n\
             \t\t\t{\n\t\t\t\tstatic uint64_t ns_wisch_ms;\n\t\t\t\tstatic bool ns_wisch_seite;\n\
             \t\t\t\tuint64_t ns_jetzt;\n\
             \t\t\t\tnsu_getmonotonic_ms(&ns_jetzt);\n\
             \t\t\t\tif (ns_wisch_seite && ns_jetzt - ns_wisch_ms < 300) {\n\
             \t\t\t\t\tNS_MESS(ns_mess_scroll_us, widget_scroll_y(gw, d, false));\n\
             \t\t\t\t} else {\n\
             \t\t\t\t\tNS_MESS(ns_mess_scroll_us, ns_wisch_seite = !browser_window_scroll_at_point(gw->bw, x, y, 0, d));\n\
             \t\t\t\t\tif (ns_wisch_seite)\n\t\t\t\t\t\twidget_scroll_y(gw, d, false);\n\
             \t\t\t\t}\n\
             \t\t\t\tns_wisch_ms = ns_jetzt;\n\t\t\t}\n\
             \t\t\tbreak;\n\t\t}\n",
        ),
        // B5: Pinch-Zoom nach jedem Ereignis-Durchlauf (0,5- bis 3-fach)
        (
            "\t\tfbtk_redraw(fbtk);\n\t}\n}\n",
            "\t\t/* ESP32-OS (B5): quer gewischt, Pinch-Zoom (c/touch.c) */\n\
             \t\t{\n\t\t\tint q = ns_touch_quer_nehmen();\n\
             \t\t\tif (q != 0 && ns_tab_aktiv() != NULL)\n\t\t\t\tns_rolle_quer(ns_tab_aktiv(), q);\n\t\t}\n\
             \t\t{\n\t\t\tdouble f;\n\
             \t\t\tif (ns_touch_zoom_nehmen(&f) && ns_tab_bw() != NULL) {\n\
             \t\t\t\tfloat s = browser_window_get_scale(ns_tab_bw()) * (float)f;\n\
             \t\t\t\tif (s < 0.5f)\n\t\t\t\t\ts = 0.5f;\n\
             \t\t\t\tif (s > 3.0f)\n\t\t\t\t\ts = 3.0f;\n\
             \t\t\t\tbrowser_window_set_scale(ns_tab_bw(), s, true);\n\
             \t\t\t\tns_touch_zoom_neu();\n\
             \t\t\t}\n\t\t}\n\
             \t\tNS_MESS(ns_mess_zeichnen_us, fbtk_redraw(fbtk));\n\
             \t\tNS_MESS(ns_mess_ausgabe_us, ns_bild_fertig()); /* H4 (c/nativ.c) */\n\t}\n}\n",
        ),
        // B3: Zwischenspeicher am Board begrenzen (vor netsurf_init)
        (
            "\tnsoption_commandline(&argc, argv, nsoptions);\n",
            "\tnsoption_commandline(&argc, argv, nsoptions);\n\
             #ifdef NS_SPEICHER_CACHE\n\
             \t/* ESP32-OS (B3): Zwischenspeicher begrenzt (Heap des Browsers 10 MB) */\n\
             \tnsoption_set_int(memory_cache_size, NS_SPEICHER_CACHE);\n\
             #endif\n\
             \t/* ESP32-OS (B3, PC-Tests): Grenze per Umgebung */\n\
             \t{\n\t\tconst char *grenze = getenv(\"NS_CACHE_GRENZE\");\n\
             \t\tif (grenze != NULL && grenze[0] != '\\0')\n\
             \t\t\tnsoption_set_int(memory_cache_size, atoi(grenze));\n\t}\n\
             \t/* ESP32-OS (Z27): Werkzeugleiste 40 px (Tippflaechen, vorher 30) */\n\
             \tnsoption_set_int(fb_toolbar_size, 40);\n\
             \t/* ESP32-OS (Z83): schmale Bildlaufleisten */\n\
             \tnsoption_set_int(fb_furniture_size, 10);\n\
             \t/* ESP32-OS (B4): Datenordner, Cookie-Dateien */\n\
             \tns_daten_optionen();\n",
        ),
        // Z83: Zurück, Vor, Laden/Anhalten, Adresse, Merken, Tabs, Menü
        ("#define NSFB_TOOLBAR_DEFAULT_LAYOUT \"blfsrutc\"", "#define NSFB_TOOLBAR_DEFAULT_LAYOUT \"bfrumcv\""),
        (
            "\tbrowser_window_reload(bw, true);\n\treturn 1;\n}\n",
            "\tbrowser_window_reload(bw, true);\n\treturn 1;\n}\n\n/* ESP32-OS (B4): Lesezeichen und Verlauf (c/lesezeichen.c) */\nvoid ns_lesezeichen_umschalten(struct browser_window *bw);\nvoid ns_daten_optionen(void);\nvoid ns_daten_start(void);\nvoid ns_daten_ende(void);\nvoid ns_ohne_js_ladestart(struct browser_window *bw);\n\nstatic int\nns_merken_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)\n{\n\tif (cbi->event->type != NSFB_EVENT_KEY_UP)\n\t\treturn 0;\n\tns_lesezeichen_umschalten(cbi->context);\n\treturn 1;\n}\n",
        ),
        (
            "\t\t\twidget = fbtk_create_button(toolbar, \n\t\t\t\t\t\t    (xdir == 1) ? xpos : \n\t\t\t\t\t\t     xpos - left_arrow.width, \n\t\t\t\t\t\t    padding, \n\t\t\t\t\t\t    left_arrow.width, \n\t\t\t\t\t\t    -padding, \n\t\t\t\t\t\t    frame_col, \n\t\t\t\t\t\t    &left_arrow, \n\t\t\t\t\t\t    fb_leftarrow_click, \n\t\t\t\t\t\t    gw);\n",
            "\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_RUND, NS_Z_ZURUECK, NULL, 0, fb_leftarrow_click, gw, gw);\n",
        ),
        (
            "\t\t\twidget = fbtk_create_button(toolbar,\n\t\t\t\t\t\t    (xdir == 1)?xpos : \n\t\t\t\t\t\t     xpos - right_arrow.width,\n\t\t\t\t\t\t    padding,\n\t\t\t\t\t\t    right_arrow.width,\n\t\t\t\t\t\t    -padding,\n\t\t\t\t\t\t    frame_col,\n\t\t\t\t\t\t    &right_arrow,\n\t\t\t\t\t\t    fb_rightarrow_click,\n\t\t\t\t\t\t    gw);\n",
            "\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_RUND, NS_Z_VOR, NULL, 0, fb_rightarrow_click, gw, gw);\n",
        ),
        (
            "\t\t\twidget = fbtk_create_button(toolbar,\n\t\t\t\t\t\t    (xdir == 1)?xpos : \n\t\t\t\t\t\t     xpos - reload.width,\n\t\t\t\t\t\t    padding,\n\t\t\t\t\t\t    reload.width,\n\t\t\t\t\t\t    -padding,\n\t\t\t\t\t\t    frame_col,\n\t\t\t\t\t\t    &reload,\n\t\t\t\t\t\t    fb_reload_click,\n\t\t\t\t\t\t    gw->bw);\n",
            "\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_RUND, NS_Z_LADEN, NULL, 0, ns_laden_klick, gw, gw);\n",
        ),
        (
            "\t\tcase 't': /* throbber/activity indicator */\n\t\t\twidget = fbtk_create_bitmap(",
            "\t\tcase 'm': /* ESP32-OS (B4): Lesezeichen merken */\n\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_RUND, NS_Z_STERN, NULL, 0, ns_merken_klick, gw->bw, gw);\n\t\t\tns_tab_stern_setzen(gw, widget);\n\t\t\tbreak;\n\n\t\tcase 'v': /* ESP32-OS (Z83): Menü */\n\t\t\twidget = ns_knopf_anlegen(toolbar, NS_X(NS_KNOPF_BREITE), padding, NS_KNOPF_BREITE, -padding,\n\t\t\t\t\t\t  NS_ART_RUND, NS_Z_MENUE, NULL, 0, ns_menue_klick, gw, gw);\n\t\t\tbreak;\n\n\t\tcase 't': /* throbber/activity indicator */\n\t\t\twidget = fbtk_create_bitmap(",
        ),
        (
            "\t\tcase 't': /* throbber/activity indicator */\n\t\t\twidget = gw->throbber;\n",
            "\t\tcase 'm': /* ESP32-OS: Stern und Menü bleiben, wo sie sind (die\n\t\t\t   * Fläche ändert ihre Grösse nicht) */\n\t\tcase 'v':\n\t\t\twidget = NULL;\n\t\t\tw = NS_KNOPF_BREITE;\n\t\t\tbreak;\n\n\t\tcase 't': /* throbber/activity indicator */\n\t\t\twidget = gw->throbber;\n",
        ),
        (
            "\tfbtk_set_text(g->url, nsurl_access(url));\n\treturn NSERROR_OK;\n",
            "\tns_adresse_setzen(g->url, ns_adresse_zeigen(nsurl_access(url)));\n\t/* ESP32-OS (B4): Stern: gemerkt? */\n\tns_merken_knopf_neu();\n\tfb_update_back_forward(g);\n\treturn NSERROR_OK;\n",
        ),
        (
            "\tif (browser_window_back_available(bw))\n",
            "\tif (!ns_js_verlauf(bw, -1, true) && browser_window_back_available(bw))\n",
        ),
        (
            "\tif (browser_window_forward_available(bw))\n",
            "\tif (!ns_js_verlauf(bw, 1, true) && browser_window_forward_available(bw))\n",
        ),
        (
            "\tg->throbber_index = 0;\n\tframebuffer_schedule(100, throbber_advance, g);\n",
            "\tg->throbber_index = 0;\n\tframebuffer_schedule(100, throbber_advance, g);\n\
             \t/* ESP32-OS: Rückfall ohne JavaScript, wenn die Seite nicht erscheint */\n\
             \tns_ohne_js_ladestart(g->bw);\n",
        ),
        (
            "\tret = netsurf_init(NULL);\n\tif (ret != NSERROR_OK) {\n\t\tdie(\"NetSurf failed to initialise\");\n\t}\n",
            "\tret = netsurf_init(NULL);\n\tif (ret != NSERROR_OK) {\n\t\tdie(\"NetSurf failed to initialise\");\n\t}\n\n\
             \t/* ESP32-OS (B2): Suchanbieter (SearchEngines, DuckDuckGo-HTML zuerst).\n\
             \t * Ohne search_web_select_provider: Es holte bei jedem Start das Symbol\n\
             \t * des Anbieters aus dem Netz, das hier niemand zeigt. */\n\
             \t{\n\t\tchar *anbieter = filepath_find(respaths, \"SearchEngines\");\n\
             \t\tsearch_web_init(anbieter);\n\t\tfree(anbieter);\n\t}\n\
             \t/* ESP32-OS (B4): Adressen (Verlauf) und Lesezeichen laden */\n\
             \tns_daten_start();\n",
        ),
        (
            "\turldb_save_cookies(nsoption_charp(cookie_jar));\n\n\tframebuffer_finalise();\n",
            "\t/* ESP32-OS (B4): Verlauf und Lesezeichen speichern */\n\
             \tns_daten_ende();\n\
             \tns_ende_schritt(\"Verlauf und Lesezeichen gespeichert\");\n\
             \tns_cookies_speichern();\n\
             \tns_ende_schritt(\"Cookies gespeichert\");\n\
             \tns_programm_fertig();\n\n\tframebuffer_finalise();\n",
        ),
        // Extremtest 7.12.: Schliessen beim Laden dauerte Sekunden – jeder
        // Schritt des Beendens mit der Zeit seit dem Schliessen-Knopf im Log
        (
            "\t\tframebuffer_run();\n\n\t\tbrowser_window_destroy(bw);\n\t}\n\n\tnetsurf_exit();\n",
            "\t\tframebuffer_run();\n\t\tns_ende_schritt(\"Hauptschleife verlassen\");\n\n\
             \t\tbrowser_window_destroy(bw);\n\t\tns_ende_schritt(\"Browserfenster zerstört\");\n\t}\n\n\
             \tnetsurf_exit();\n\tns_ende_schritt(\"netsurf_exit fertig\");\n",
        ),
        // B5 (Board): Zeitmessung je Bild beim Scrollen – Verschieben
        // (nsfb_plot_copy), Seite zeichnen, an die Fläche geben
        (
            "static void\nfb_pan(fbtk_widget_t *widget,\n",
            "#ifdef ESP_PLATFORM\n\
             #include \"esp_timer.h\"\n\
             /* ESP32-OS (B5): Messung, ausgegeben von c/flaeche_esp32os.c */\n\
             int64_t ns_mess_kopie_us, ns_mess_seite_us, ns_mess_ausgabe_us;\n\
             int64_t ns_mess_planer_us, ns_mess_zeichnen_us, ns_mess_scroll_us;\n\
             unsigned ns_mess_seite_n, ns_mess_seite_px;\n\
             #define NS_MESS(v, x) do { int64_t ns_t0 = esp_timer_get_time(); x; v += esp_timer_get_time() - ns_t0; } while (0)\n\
             #else\n\
             #define NS_MESS(v, x) x\n\
             #endif\n\n\
             static void\nfb_pan(fbtk_widget_t *widget,\n",
        ),
        (
            "\t\t/* move part that remains visible up */\n\t\tnsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox);\n",
            "\t\t/* move part that remains visible up */\n\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n",
        ),
        (
            "\t\t/* move part that remains visible down */\n\t\tnsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox);\n",
            "\t\t/* move part that remains visible down */\n\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n",
        ),
        (
            "\tbrowser_window_redraw(bw,\n\t\t\tx - bwidget->scrollx,\n\t\t\ty - bwidget->scrolly,\n\t\t\t&clip, &ctx);\n",
            "#ifdef ESP_PLATFORM\n\
             \tns_mess_seite_n++;\n\
             \tns_mess_seite_px += (unsigned)((clip.x1 - clip.x0) * (clip.y1 - clip.y0));\n\
             #endif\n\
             \tNS_MESS(ns_mess_seite_us, browser_window_redraw(bw,\n\t\t\tx - bwidget->scrollx,\n\t\t\ty - bwidget->scrolly,\n\t\t\t&clip, &ctx));\n",
        ),

        (
            // B7: Rollen ist im Framebuffer nur vorgemerkt (pan, beim
            // nächsten Zeichnen) – die Lage zählt das Vorgemerkte mit, sonst
            // sähe scrollTo → scrollY die alte Lage
            "\t*sx = bwidget->scrollx;\n\t*sy = bwidget->scrolly;\n",
            "\t/* ESP32-OS (B7): vorgemerktes Rollen mitzählen */\n\t*sx = bwidget->scrollx + bwidget->panx;\n\t*sy = bwidget->scrolly + bwidget->pany;\n",
        ),
        // Q2.4: Meldungsleiste oben über der Seite (c/meldung.c)
        (
            "static void throbber_advance(void *pw);\n",
            "static void throbber_advance(void *pw);\n/* ESP32-OS (Q2.4): Meldungsleiste oben (c/meldung.c, Erklärung in c/meldung.h) */\n\
             void ns_meldung_anlegen(struct gui_window *gw, fbtk_widget_t *fenster, int y, int breite);\n\
             void ns_meldung_lage(struct gui_window *gw, int y, int breite);\n\
             void ns_meldung_weg(struct gui_window *gw);\n\
             void ns_meldung_laden(struct gui_window *gw, struct browser_window *bw, bool an);\n\
             void ns_meldung_ueber_seite(struct gui_window *gw);\n\
             int ns_meldung_hoehe_bw(struct browser_window *bw);\n",
        ),
        (
            "\t/* browser widget */\n\tcreate_browser_widget(gw, toolbar_height, nsoption_int(fb_furniture_size));\n",
            "\t/* ESP32-OS: Die Seite reicht bis an den Rand des Fensters; die Griffe\n\
             \t * der Bildlaufleisten legt der Kern darüber (c/rolle.h) */\n\
             \tfbtk_set_mapping(gw->hscroll, false);\n\
             \tfbtk_set_mapping(gw->vscroll, false);\n\
             \tfbtk_set_mapping(gw->bottom_right, false);\n\
             \t/* browser widget */\n\tcreate_browser_widget(gw, toolbar_height, 0);\n\
             \t/* ESP32-OS (Q2.4): Meldungsleiste über der Seite – nach dem Browser\n\
             \t * angelegt, liegt sie oben und wird nach ihm gezeichnet */\n\
             \tns_meldung_anlegen(gw, gw->window, toolbar_height, fbtk_get_width(gw->window));\n",
        ),
        (
            "\tresize_browser_widget(gw,\n\t\t\t0, toolbar_height,\n\t\t\twidth - furniture_width,\n\t\t\theight - furniture_width - toolbar_height);\n}\n",
            "\tresize_browser_widget(gw,\n\t\t\t0, toolbar_height,\n\t\t\twidth, height - toolbar_height);\n\
             \t/* ESP32-OS (Q2.4) */\n\tns_meldung_lage(gw, toolbar_height, width);\n}\n",
        ),
        (
            "\t\tfb_redraw(widget, bwidget, gw->bw);\n\t}\n\treturn 0;\n}\n",
            "\t\tfb_redraw(widget, bwidget, gw->bw);\n\t}\n\
             \t/* ESP32-OS (Q2.4): Meldungsleiste wieder über die Seite */\n\tns_meldung_ueber_seite(gw);\n\treturn 0;\n}\n",
        ),
        (
            "\t\tsrcbox.x0 = x;\n\t\tsrcbox.y0 = y;\n\t\tsrcbox.x1 = srcbox.x0 + width;\n\t\tsrcbox.y1 = srcbox.y0 + height + bwidget->pany;\n\n\
             \t\tdstbox.x0 = x;\n\t\tdstbox.y0 = y - bwidget->pany;\n\t\tdstbox.x1 = dstbox.x0 + width;\n\t\tdstbox.y1 = dstbox.y0 + height + bwidget->pany;\n\n\
             \t\t/* move part that remains visible up */\n\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n\n\
             \t\t/* redraw newly exposed area */\n\t\tbwidget->scrolly += bwidget->pany;\n\t\tfb_queue_redraw(widget, 0, 0, width, - bwidget->pany);\n",
            "\t\t/* ESP32-OS (Q2.4): die Meldungsleiste oben nicht mitschieben */\n\
             \t\tint hb = ns_meldung_hoehe_bw(bw);\n\
             \t\tsrcbox.x0 = x;\n\t\tsrcbox.y0 = y + hb;\n\t\tsrcbox.x1 = srcbox.x0 + width;\n\t\tsrcbox.y1 = y + height + bwidget->pany;\n\n\
             \t\tdstbox.x0 = x;\n\t\tdstbox.y0 = y + hb - bwidget->pany;\n\t\tdstbox.x1 = dstbox.x0 + width;\n\t\tdstbox.y1 = y + height;\n\n\
             \t\t/* move part that remains visible up */\n\t\tif (srcbox.y1 > srcbox.y0)\n\t\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n\n\
             \t\t/* redraw newly exposed area */\n\t\tbwidget->scrolly += bwidget->pany;\n\t\tfb_queue_redraw(widget, 0, 0, width, hb - bwidget->pany);\n",
        ),
        (
            "\tns_ohne_js_ladestart(g->bw);\n",
            "\tns_ohne_js_ladestart(g->bw);\n\t/* ESP32-OS (Q2.4): „Lädt …“ */\n\tns_meldung_laden(g, g->bw, true);\n\tif (g->reload != NULL)\n\t\tfbtk_request_redraw(g->reload);\n",
        ),
        (
            "\tgw->throbber_index = -1;\n\tfbtk_set_bitmap(gw->throbber, &throbber0);\n",
            "\tgw->throbber_index = -1;\n\tfbtk_set_bitmap(gw->throbber, &throbber0);\n\t/* ESP32-OS (Q2.4): Laden fertig (Hinweis oder weg) */\n\tns_meldung_laden(gw, gw->bw, false);\n\tns_design_geladen(gw);\n\tif (gw->reload != NULL)\n\t\tfbtk_request_redraw(gw->reload);\n",
        ),
        // Z83: Aussehen (c/aussehen.c)
        (
            "\tfbtk_set_bitmap(gw->back,\n\t\t\t(browser_window_back_available(bw)) ?\n\t\t\t&left_arrow : &left_arrow_g);\n\tfbtk_set_bitmap(gw->forward,\n\t\t\t(browser_window_forward_available(bw)) ?\n\t\t\t&right_arrow : &right_arrow_g);\n",
            "\t/* ESP32-OS (Z83): die Knöpfe fragen selbst, ob es zurück oder vor geht */\n\t(void)bw;\n\tif (gw->back != NULL)\n\t\tfbtk_request_redraw(gw->back);\n\tif (gw->forward != NULL)\n\t\tfbtk_request_redraw(gw->forward);\n",
        ),
        (
            "\tfbtk_set_handler(toolbar, \n\t\t\t FBTK_CBT_POINTERENTER, \n",
            "\t/* ESP32-OS (Z83): Grund = Glas des Fensters */\n\tfbtk_set_handler(toolbar, FBTK_CBT_REDRAW, ns_grund_malen, NULL);\n\tfbtk_set_handler(toolbar, \n\t\t\t FBTK_CBT_POINTERENTER, \n",
        ),
        (
            "\tstatusbar_width = nsoption_int(toolbar_status_size) *\n\t\tfbtk_get_width(gw->window) / 10000;\n",
            "\t/* ESP32-OS (Z83): keine Statuszeile (Laden, Fehler und Hinweise zeigt\n\t * die Meldungsleiste, c/meldung.c) */\n\tstatusbar_width = 0;\n",
        ),
        (
            "\t\t\t\t      statusbar_width, furniture_width,\n\t\t\t\t      FB_FRAME_COLOUR, FB_COLOUR_BLACK,\n\t\t\t\t      false);\n",
            "\t\t\t\t      1, furniture_width,\n\t\t\t\t      FB_FRAME_COLOUR, FB_COLOUR_BLACK,\n\t\t\t\t      false);\n\tfbtk_set_mapping(gw->status, false);\n",
        ),
        (
            "\tstatusbar_width = nsoption_int(toolbar_status_size) * width / 10000;\n",
            "\tstatusbar_width = 0;\n",
        ),
        (
            "\t\t\tstatusbar_width, furniture_width);\n\tfbtk_reposition_hscroll(",
            "\t\t\t1, furniture_width);\n\tfbtk_reposition_hscroll(",
        ),
        (
            "\tgw->bottom_right = widget;\n",
            "\tfbtk_set_handler(widget, FBTK_CBT_REDRAW, ns_grund_malen, NULL);\n\tgw->bottom_right = widget;\n",
        ),
        (
            "\tns_ohne_js_fenster_weg(gw->bw);\n",
            "\tns_ohne_js_fenster_weg(gw->bw);\n\tns_adresse_weg(gw->url);\n\tns_meldung_weg(gw);\n",
        ),
        // H4: echte Displaypunkte (c/nativ.c). Rollen schiebt um ganze
        // Gerätepunkte, die Seite rundet nach dem Ort in der Seite, und jeder
        // Rand wird einen Punkt weiter gezeichnet
        (
            "void ns_meldung_ueber_seite(struct gui_window *gw);\n",
            "void ns_meldung_ueber_seite(struct gui_window *gw);\n#include \"nativ.h\"\n",
        ),
        (
            "\t\t/* move part that remains visible up */\n\t\tif (srcbox.y1 > srcbox.y0)\n\t\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n",
            "\t\t/* move part that remains visible up */\n\t\tif (srcbox.y1 > srcbox.y0)\n\t\t\tNS_MESS(ns_mess_kopie_us, ns_nativ_schieben(nsfb, &srcbox, &dstbox, bwidget->scrollx, bwidget->scrolly, 0, bwidget->pany));\n",
        ),
        (
            "\t\t/* move part that remains visible down */\n\t\tNS_MESS(ns_mess_kopie_us, nsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox));\n",
            "\t\t/* move part that remains visible down */\n\t\tNS_MESS(ns_mess_kopie_us, ns_nativ_schieben(nsfb, &srcbox, &dstbox, bwidget->scrollx, bwidget->scrolly, 0, bwidget->pany));\n",
        ),
        (
            "\t\t/* move part that remains visible left */\n\t\tnsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox);\n",
            "\t\t/* move part that remains visible left */\n\t\tns_nativ_schieben(nsfb, &srcbox, &dstbox, bwidget->scrollx, bwidget->scrolly, bwidget->panx, 0);\n",
        ),
        (
            "\t\t/* move part that remains visible right */\n\t\tnsfb_plot_copy(nsfb, &srcbox, nsfb, &dstbox);\n",
            "\t\t/* move part that remains visible right */\n\t\tns_nativ_schieben(nsfb, &srcbox, &dstbox, bwidget->scrollx, bwidget->scrolly, bwidget->panx, 0);\n",
        ),
        (
            "\tclip.x1 = bwidget->redraw_box.x1;\n\tclip.y1 = bwidget->redraw_box.y1;\n",
            "\tclip.x1 = bwidget->redraw_box.x1;\n\tclip.y1 = bwidget->redraw_box.y1;\n\
             \t{\n\t\tint rand = ns_nativ_seite(nsfb, x, y, fbtk_get_width(widget), fbtk_get_height(widget), bwidget->scrollx, bwidget->scrolly);\n\
             \t\tclip.x0 -= rand;\n\t\tclip.y0 -= rand;\n\t\tclip.x1 += rand;\n\t\tclip.y1 += rand;\n\t}\n",
        ),
        (
            "\t\tnsfb_plot_line(nsfb, &line, &pen);\n\t}\n",
            "\t\tnsfb_plot_line(nsfb, &line, &pen);\n\t}\n\tns_nativ_seite_ende();\n",
        ),
        (
            "static int fb_browser_window_destroy(fbtk_widget_t *widget,\n",
            "/* Alles neu zeichnen, auch die ganze Seite (Ereignis 1 des Fensters) */\n\
             void ns_alles_neu(void);\n\
             void ns_alles_neu(void)\n{\n\tstruct gui_window *g;\n\
             \tfor (g = window_list; g != NULL; g = g->next) {\n\
             \t\tfb_queue_redraw(g->browser, 0, 0, fbtk_get_width(g->browser), fbtk_get_height(g->browser));\n\
             \t\tfbtk_request_redraw(g->window);\n\t}\n}\n\n\
             static int fb_browser_window_destroy(fbtk_widget_t *widget,\n",
        ),
        // H6: Die Seite rollt auf einer Rollfläche (c/rolle.h)
        (
            "\tint panx, pany; /**< Panning required. */\n};\n",
            "\tint panx, pany; /**< Panning required. */\n};\n\n/* ESP32-OS (H6) */\n#include <libnsfb_cursor.h>\n#include \"rolle.h\"\n",
        ),
        (
            "\tstruct browser_widget_s *bwidget = fbtk_get_userpw(widget);\n\n\tbwidget->redraw_box.x0 = min(bwidget->redraw_box.x0, x0);\n",
            "\tstruct browser_widget_s *bwidget = fbtk_get_userpw(widget);\n\n\tif (ns_rolle_umleiten(widget, x0, y0, x1, y1))\n\t\treturn;\n\n\tbwidget->redraw_box.x0 = min(bwidget->redraw_box.x0, x0);\n",
        ),
        (
            "\tNSLOG(netsurf, DEEPDEBUG, \"window scroll\");\n",
            "\tns_rolle_abgleich(gw);\n",
        ),
        (
            "\tif ((bwidget->scrolly + bwidget->pany) > (content_height - height))\n\t\tbwidget->pany = (content_height - height) - bwidget->scrolly;\n",
            "\tif ((bwidget->scrolly + bwidget->pany) > ns_rolle_hoechstens(content_height, height))\n\t\tbwidget->pany = ns_rolle_hoechstens(content_height, height) - bwidget->scrolly;\n",
        ),
        (
            "\tif (abs) {\n\t\tbwidget->panx = x - bwidget->scrollx;\n",
            "\tns_rolle_abgleich(gw);\n\tif (abs) {\n\t\tbwidget->panx = x - bwidget->scrollx;\n",
        ),
        (
            "\tif (bwidget->pan_required) {\n\t\tfb_pan(widget, bwidget, gw->bw);\n",
            "\tns_rolle_vor_bild(gw, bwidget);\n\n\tif (bwidget->pan_required) {\n\t\tfb_pan(widget, bwidget, gw->bw);\n",
        ),
        (
            "\tns_meldung_ueber_seite(gw);\n\treturn 0;\n",
            "\tns_meldung_ueber_seite(gw);\n\tns_rolle_nach_bild(gw);\n\treturn 0;\n",
        ),
        (
            "void ns_alles_neu(void)\n{\n\tstruct gui_window *g;\n",
            "void ns_alles_neu(void)\n{\n\tstruct gui_window *g;\n\trolle.zwang = true;\n",
        ),
        (
            "\tint y = cbi->y + bwidget->scrolly;\n\tuint64_t time_now;\n",
            "\tint y = cbi->y + ns_rolle_oben(gw, bwidget);\n\tuint64_t time_now;\n",
        ),
        (
            "\tint y = cbi->y + bwidget->scrolly;\n\n\tif (gui_drag.state == GUI_DRAG_PRESSED &&\n",
            "\tint y = cbi->y + ns_rolle_oben(gw, bwidget);\n\n\tif (gui_drag.state == GUI_DRAG_PRESSED &&\n",
        ),
        (
            "\t\t\t\trect->y1 - bwidget->scrolly);\n\t} else {\n",
            "\t\t\t\trect->y1 - bwidget->scrolly);\n\t} else if (!ns_rolle_ganz(g)) {\n",
        ),
        (
            "\t*sy = bwidget->scrolly + bwidget->pany;\n",
            "\t*sy = bwidget->pan_required ? bwidget->scrolly + bwidget->pany : ns_rolle_oben(g, bwidget);\n",
        ),
        (
            "\tfbtk_set_scroll_parameters(gw->vscroll, 0, h,\n\t\t\tfbtk_get_height(gw->browser), 100);\n",
            "\tfbtk_set_scroll_parameters(gw->vscroll, 0, h,\n\t\t\tfbtk_get_height(gw->browser), 100);\n\tns_rolle_hoehe(gw, h);\n\
             \t/* Ist sie schmaler geworden? */\n\
             \t{\n\t\tconst struct browser_widget_s *b = fbtk_get_userpw(gw->browser);\n\
             \t\tns_rolle_nach_x(gw, b->scrollx + b->panx);\n\t}\n",
        ),
        (
            "\t\tNS_MESS(ns_mess_zeichnen_us, fbtk_redraw(fbtk));\n",
            "\t\tns_rolle_takt();\n\t\tNS_MESS(ns_mess_zeichnen_us, fbtk_redraw(fbtk));\n\t\tns_rolle_nachmelden();\n",
        ),
        (
            "\tns_meldung_weg(gw);\n",
            "\tns_meldung_weg(gw);\n\tns_rolle_fenster_weg(gw);\n",
        ),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "gui.c: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (gui_kopie) aus frontends/framebuffer/gui.c. */\n{t}");
    let datei = ziel.join("gui.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("gui.c");
    }
    datei
}

/// `content/handlers/html/html.c` als geprüfte Kopie: eine Seite auf der
/// Liste „ohne JavaScript“ (c/ohne_js.c, Rückfallebene und Knopf) wird ohne
/// Skripte angelegt (`enable_scripting`, wirkt auf Parser, Skripte und
/// `<noscript>`).
fn html_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("netsurf/content/handlers/html/html.c");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).expect("html.c").replace("\r\n", "\n");
    for (alt, neu) in [
        (
            "#include \"html/layout.h\"\n",
            "#include \"html/layout.h\"\n\
             /* ESP32-OS: Seiten ohne JavaScript (c/ohne_js.c) */\n\
             bool ns_ohne_js(struct nsurl *url);\n\
             /* ESP32-OS: Design des Systems (src/aussehen.rs, c/design.c) */\n\
             bool ns_dunkel(void);\n\
             void ns_zwischendurch(void); /* c/spaet.c */\n\
             struct form_control;\n\
             bool ns_auswahl_rollen(struct form_control *control, int x, int y, int scry);\n",
        ),
        ("(nsoption_bool(prefer_dark_mode)) ?\n", "ns_dunkel() ?\n"),
        // K350: 32 KB lesen dauert am Board bis 0,6 s; dazwischen wirkt das Kreuz
        (
            "\tdom_ret = dom_hubbub_parser_parse_chunk(html->parser,\n\t\t\t\t\t      (const uint8_t *) data,\n\t\t\t\t\t      size);\n\n\terr = libdom_hubbub_error_to_nserror(dom_ret);\n",
            "\tunsigned int ab = 0;\n\tdo {\n\t\tunsigned int n = size - ab > 2048 ? 2048 : size - ab;\n\n\t\tdom_ret = dom_hubbub_parser_parse_chunk(html->parser,\n\t\t\t\t(const uint8_t *) data + ab, n);\n\t\terr = libdom_hubbub_error_to_nserror(dom_ret);\n\t\tab += n;\n\t\tns_zwischendurch();\n\t} while (err == NSERROR_OK && ab < size);\n",
        ),
        // Voller Speicher: eine halb angelegte Seite ganz aufräumen
        (
            "\terror = html_css_new_stylesheets(html);\n\tif (error != NSERROR_OK) {\n\t\tcontent_broadcast_error(&html->base, error, NULL);\n\t\tfree(html);\n\t\treturn error;\n\t}\n",
            "\terror = html_css_new_stylesheets(html);\n\tif (error != NSERROR_OK) {\n\t\tcontent_broadcast_error(&html->base, error, NULL);\n\t\thtml_destroy(&html->base);\n\t\tlwc_string_unref(html->base.mime_type);\n\t\tfree(html->base.user_list);\n\t\tfree(html->base.title);\n\t\tfree(html->base.fallback_charset);\n\t\tfree(html);\n\t\treturn error;\n\t}\n",
        ),
        (
            "static nserror\nhtml_create(const content_handler *handler,\n",
            "static void html_destroy(struct content *c);\n\nstatic nserror\nhtml_create(const content_handler *handler,\n",
        ),
        // Eine offene Auswahlliste liegt über der Seite (form.c-Kopie)
        (
            "\t/* TODO: invert order; visit deepest box first */\n",
            "\tif (html->visible_select_menu != NULL && ns_auswahl_rollen(html->visible_select_menu, x, y, scry))\n\t\treturn true;\n\n\
             \t/* TODO: invert order; visit deepest box first */\n",
        ),
        (
            // Z25: Wechselt der Parser die Zeichenkodierung, beginnt er mit
            // einem neuen Dokument – die JS-Laufzeit des ersten Durchgangs
            // (Zeitgeber, Hörer, Hüllen) hinge sonst am alten
            "\t/* Destroy binding */\n\tdom_hubbub_parser_destroy(html->parser);\n",
            "\t/* ESP32-OS (Z25): JS-Laufzeit des ersten Durchgangs verwerfen, der\n\
             \t * neue Durchgang legt sie für das neue Dokument an */\n\
             \tif (html->jsthread != NULL) {\n\
             \t\tjs_destroythread(html->jsthread);\n\
             \t\thtml->jsthread = NULL;\n\
             \t}\n\n\
             \t/* Destroy binding */\n\tdom_hubbub_parser_destroy(html->parser);\n",
        ),
        (
            "\tc->enable_scripting = nsoption_bool(enable_javascript);\n",
            "\tc->enable_scripting = nsoption_bool(enable_javascript) && !ns_ohne_js(content_get_url(&c->base));\n",
        ),
        (
            // B7: DOMContentLoaded früh – html_begin_conversion wartet auf alle
            // Abrufe (auch Bilder); DCL gehört ans Ende des Parsens (nach den
            // aufgeschobenen Skripten). Den Parse wie dort abschliessen, falls
            // kein synchrones Skript mehr aussteht.
            "static bool html_convert(struct content *c)\n{\n",
            "/* ESP32-OS (B7): DOMContentLoaded, sobald das Parsen fertig ist und alle\n\
             \x20* aufgeschobenen Skripte da sind (nicht erst nach allen Bildern). */\n\
             static void ns_dcl_frueh(html_content *htmlc)\n{\n\
             \tunsigned int i;\n\
             \tif (htmlc->jsthread == NULL)\n\t\treturn;\n\
             \tif (htmlc->parse_completed == false) {\n\
             \t\tdom_hubbub_error e = dom_hubbub_parser_completed(htmlc->parser);\n\
             \t\tif (e != DOM_HUBBUB_OK)\n\
             \t\t\treturn; /* synchrones Skript steht aus: später in html_begin_conversion */\n\
             \t\thtmlc->parse_completed = true;\n\t}\n\
             \tfor (i = 0; i != htmlc->scripts_count; i++) {\n\
             \t\tstruct html_script *s = &htmlc->scripts[i];\n\
             \t\tif (s->already_started || s->type != HTML_SCRIPT_DEFER)\n\t\t\tcontinue;\n\
             \t\tif (s->data.handle == NULL)\n\t\t\treturn;\n\
             \t\tif (content_get_status(s->data.handle) != CONTENT_STATUS_DONE &&\n\
             \t\t    content_get_status(s->data.handle) != CONTENT_STATUS_ERROR)\n\
             \t\t\treturn; /* aufgeschobenes Skript lädt noch */\n\t}\n\
             \thtml_script_exec(htmlc, true);\n\
             \tjs_fire_event(htmlc->jsthread, \"DOMContentLoaded\", htmlc->document, NULL);\n}\n\n\
             static bool html_convert(struct content *c)\n{\n",
        ),
        (
            "\thtmlc->base.active--; /* the html fetch is no longer active */\n\tNSLOG(netsurf, INFO, \"%d fetches active (%p)\", htmlc->base.active, c);\n",
            "\thtmlc->base.active--; /* the html fetch is no longer active */\n\tNSLOG(netsurf, INFO, \"%d fetches active (%p)\", htmlc->base.active, c);\n\
             \tns_dcl_frueh(htmlc); /* ESP32-OS (B7) */\n",
        ),
        (
            // B7: DOMContentLoaded – NetSurf hat an dieser Stelle nur den Kommentar
            "\t/* fire a simple event that bubbles named DOMContentLoaded at\n\t * the Document.\n\t */\n",
            "\t/* fire a simple event that bubbles named DOMContentLoaded at\n\t * the Document.\n\t */\n\
             \tif (htmlc->jsthread != NULL) /* ESP32-OS (B7) */\n\
             \t\tjs_fire_event(htmlc->jsthread, \"DOMContentLoaded\", htmlc->document, NULL);\n",
        ),
        // K260: „load“ nach dem ersten Layout (ns_js_vor_layout, c/js_quickjs.c)
        (
            "		js_fire_event(htmlc->jsthread, \"load\", htmlc->document, NULL);\n",
            "		extern void ns_js_vor_layout(struct jsthread *thread);\n		ns_js_vor_layout(htmlc->jsthread);\n",
        ),
        (
            "	content_set_ready(&c->base);\n\n	html_proceed_to_done(c);\n",
            "	content_set_ready(&c->base);\n\n	if (c->jsthread != NULL)\n		js_fire_event(c->jsthread, \"load\", c->document, NULL);\n\n	html_proceed_to_done(c);\n",
        ),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "html.c: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (html_kopie) aus content/handlers/html/html.c. */\n{t}");
    let datei = ziel.join("html.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("html.c");
    }
    datei
}

/// `frontends/framebuffer/fbtk/fbtk.c` als geprüfte Kopie (B6): jede
/// Schreibmarke – Formularfeld einer Seite oder Adressleiste – läuft über
/// `fbtk_set_caret`; dort meldet die Kopie dem Kern, ob ein Textfeld den
/// Fokus hat und wo es liegt (Bildschirmtastatur erscheint, verdeckt das
/// Feld nicht, verschwindet wieder).
fn fbtk_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("netsurf/frontends/framebuffer/fbtk/fbtk.c");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).expect("fbtk.c").replace("\r\n", "\n");
    for (alt, neu) in [
        (
            "#include \"widget.h\"\n",
            "#include \"widget.h\"\n\n\
             /* ESP32-OS (B6): Textfeld-Fokus an den Kern (netsurf/src/lib.rs) */\n\
             void ns_tastatur_fokus(int an, int x, int y, int hoehe);\n\
             /* gui.c-Kopie (c/rolle.h) */\n\
             void ns_rolle_marke(fbtk_widget_t *widget, int *x, int *y);\n",
        ),
        (
            "\t} else {\n\t\troot->u.root.caret.owner = NULL;\n\t\troot->u.root.caret.remove_cb = NULL;\n\t}\n}\n",
            "\t} else {\n\t\troot->u.root.caret.owner = NULL;\n\t\troot->u.root.caret.remove_cb = NULL;\n\t}\n\
             \t/* ESP32-OS (B6): Bildschirmtastatur – Lage im Fenster */\n\
             \tif (set)\n\t\tns_rolle_marke(widget, &x, &y);\n\
             \tns_tastatur_fokus(set, fbtk_get_absx(widget) + x, fbtk_get_absy(widget) + y, height);\n}\n",
        ),
        // B8-Review: Tabs zerstören Fenster im Betrieb (upstream nur beim
        // Beenden) – die Wurzel darf danach nicht mehr auf das Widget zeigen
        // (Eingabefokus, Zeigergriff, letztes Widget unter dem Zeiger,
        // Schreibmarke)
        (
            "\t\t\tparent->last_child = widget->prev;\n\t\t}\n\n\t\tfree(widget);\n",
            "\t\t\tparent->last_child = widget->prev;\n\t\t}\n\n\
             \t\t/* ESP32-OS (B8): Verweise der Wurzel auf das Widget löschen */\n\
             \t\t{\n\t\t\tfbtk_widget_t *wurzel = fbtk_get_root_widget(parent);\n\
             \t\t\tif (wurzel != NULL) {\n\
             \t\t\t\tif (wurzel->u.root.input == widget)\n\t\t\t\t\twurzel->u.root.input = NULL;\n\
             \t\t\t\tif (wurzel->u.root.grabbed == widget)\n\t\t\t\t\twurzel->u.root.grabbed = NULL;\n\
             \t\t\t\tif (wurzel->u.root.prev == widget)\n\t\t\t\t\twurzel->u.root.prev = NULL;\n\
             \t\t\t\tif (wurzel->u.root.caret.owner == widget) {\n\
             \t\t\t\t\twurzel->u.root.caret.owner = NULL;\n\
             \t\t\t\t\twurzel->u.root.caret.remove_cb = NULL;\n\
             \t\t\t\t\tns_tastatur_fokus(0, 0, 0, 0);\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\
             \t\tfree(widget);\n",
        ),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "fbtk.c: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (fbtk_kopie) aus frontends/framebuffer/fbtk/fbtk.c. */\n{t}");
    let datei = ziel.join("fbtk.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("fbtk.c");
    }
    datei
}

/// Upstream-Datei `rel` (unter `netsurf/`) mit geprüften Ersetzungen nach
/// `ziel/name` – jeder Originaltext muss genau einmal vorkommen.
fn kopie_mit(q: &Path, ziel: &Path, rel: &str, name: &str, ersetzungen: &[(&str, &str)]) -> PathBuf {
    kopie_aus(&q.join("netsurf"), ziel, rel, name, ersetzungen)
}

/// `content/fetchers/about/about.c` als geprüfte Kopie: about:welcome ist die
/// Startseite des Browsers.
fn about_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/fetchers/about/about.c",
        "about.c",
        &[
            (
                "static bool fetch_about_welcome_handler(struct fetch_about_context *ctx)\n{\n\tfetch_msg msg;\n",
                "bool ns_startseite_senden(struct fetch_about_context *ctx); /* c/lesezeichen.c */\n\
                 static bool fetch_about_welcome_handler(struct fetch_about_context *ctx)\n{\n\tfetch_msg msg;\n\treturn ns_startseite_senden(ctx);\n",
            ),
            ("#include \"private.h\"\n", "#include \"content/fetchers/about/private.h\"\n"),
            ("#include \"about.h\"\n", "#include \"content/fetchers/about/about.h\"\n"),
            ("#include \"blank.h\"\n", "#include \"content/fetchers/about/blank.h\"\n"),
            ("#include \"certificate.h\"\n", "#include \"content/fetchers/about/certificate.h\"\n"),
            ("#include \"config.h\"\n", "#include \"content/fetchers/about/config.h\"\n"),
            ("#include \"chart.h\"\n", "#include \"content/fetchers/about/chart.h\"\n"),
            ("#include \"choices.h\"\n", "#include \"content/fetchers/about/choices.h\"\n"),
            ("#include \"imagecache.h\"\n", "#include \"content/fetchers/about/imagecache.h\"\n"),
            ("#include \"nscolours.h\"\n", "#include \"content/fetchers/about/nscolours.h\"\n"),
            ("#include \"query.h\"\n", "#include \"content/fetchers/about/query.h\"\n"),
            ("#include \"query_auth.h\"\n", "#include \"content/fetchers/about/query_auth.h\"\n"),
            ("#include \"query_fetcherror.h\"\n", "#include \"content/fetchers/about/query_fetcherror.h\"\n"),
            ("#include \"query_privacy.h\"\n", "#include \"content/fetchers/about/query_privacy.h\"\n"),
            ("#include \"query_timeout.h\"\n", "#include \"content/fetchers/about/query_timeout.h\"\n"),
            ("#include \"atestament.h\"\n", "#include \"content/fetchers/about/atestament.h\"\n"),
        ],
    )
}

/// `desktop/scrollbar.c` als geprüfte Kopie (H6): wie viele senkrechte
/// Balken es in den Seiten gibt, und eine Frage statt eines Schritts: „Würde
/// hier etwas rollen?“ (c/rolle.h). Gezeichnet schmal, ohne Pfeile.
fn rollbalken_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "desktop/scrollbar.c",
        "scrollbar.c",
        &[
            ("#include \"desktop/scrollbar.h\"\n", "#include \"desktop/scrollbar.h\"\n\n/* ESP32-OS (H6): c/rolle.h */\nunsigned ns_rollbalken_senkrecht;\nbool ns_rollbalken_pruefen;\n"),
            (
                "nserror\nscrollbar_redraw(struct scrollbar *s,\n",
                "/* ESP32-OS: schmaler Balken ohne Pfeile und ohne Schacht über dem Inhalt,\n\
                 \x20* wie am Handy; gerollt wird mit dem Finger auf der Seite */\n\
                 nserror\n\
                 scrollbar_redraw(struct scrollbar *s, int x, int y, const struct rect *clip, float scale, const struct redraw_context *ctx)\n\
                 {\n\
                 \tstatic const plot_style_t grau = { .fill_type = PLOT_OP_TYPE_SOLID, .fill_colour = 0x8e8e8e };\n\
                 \tconst int schacht = s->length - 2 * SCROLLBAR_WIDTH, bahn = s->length - 4;\n\
                 \tint i, von, bis;\n\
                 \t(void)clip;\n\
                 \tif (schacht <= 0 || s->bar_len >= schacht)\n\
                 \t\treturn NSERROR_OK;\n\
                 \tvon = 2 + (int)((int64_t)s->bar_pos * bahn / schacht);\n\
                 \tbis = 2 + (int)((int64_t)(s->bar_pos + s->bar_len) * bahn / schacht);\n\
                 \t/* der zweite Streifen ist kürzer und breiter: runde Enden */\n\
                 \tfor (i = 0; i < 2; i++) {\n\
                 \t\tstruct rect r = { von + i, SCROLLBAR_WIDTH - 5 - i, bis - i, SCROLLBAR_WIDTH - 3 + i };\n\
                 \t\tnserror e;\n\
                 \t\tif (!s->horizontal)\n\
                 \t\t\tr = (struct rect){ r.y0, r.x0, r.y1, r.x1 };\n\
                 \t\tr.x0 = (int)((x + r.x0) * scale);\n\
                 \t\tr.y0 = (int)((y + r.y0) * scale);\n\
                 \t\tr.x1 = (int)((x + r.x1) * scale);\n\
                 \t\tr.y1 = (int)((y + r.y1) * scale);\n\
                 \t\te = ctx->plot->rectangle(ctx, &grau, &r);\n\
                 \t\tif (e != NSERROR_OK)\n\
                 \t\t\treturn e;\n\
                 \t}\n\
                 \treturn NSERROR_OK;\n\
                 }\n\
                 \n\
                 static inline nserror\n\
                 ns_balken_alt(struct scrollbar *s,\n",
            ),
            ("\t*s = scrollbar;\n\n\treturn NSERROR_OK;\n", "\t*s = scrollbar;\n\tif (!horizontal)\n\t\tns_rollbalken_senkrecht++;\n\n\treturn NSERROR_OK;\n"),
            ("\tif (s->pair != NULL) {\n\t\ts->pair->pair = NULL;\n\t}\n\tfree(s);\n", "\tif (s->pair != NULL) {\n\t\ts->pair->pair = NULL;\n\t}\n\tif (!s->horizontal)\n\t\tns_rollbalken_senkrecht--;\n\tfree(s);\n"),
            ("\t\t/* zero scroll step, or unscrollable */\n\t\treturn false;\n\t}\n", "\t\t/* zero scroll step, or unscrollable */\n\t\treturn false;\n\t}\n\tif (ns_rollbalken_pruefen)\n\t\treturn true;\n"),
        ],
    )
}

/// Bilder von NetSurf, die nur noch im Quelltext vorkommen: Die Knöpfe der
/// Werkzeugleiste zeichnet c/aussehen.c, die Ladeanzeige ist die
/// Meldungsleiste (Z83). Je ein leerer Punkt statt 2–3 KB.
const LEERE_BILDER: [&str; 22] = [
    "throbber0", "throbber1", "throbber2", "throbber3", "throbber4", "throbber5", "throbber6", "throbber7", "throbber8", "history_image", "history_image_g", "stop_image", "stop_image_g", "left_arrow",
    "left_arrow_g", "right_arrow", "right_arrow_g", "reload", "reload_g", "menu_image", "progress_image", "move_image",
];

fn leere_bilder(ziel: &Path) -> PathBuf {
    let mut t = String::from("/* Erzeugt von esp32/netsurf/build.rs (leere_bilder) */\n#include <stdbool.h>\n#include <stdint.h>\n#include <sys/types.h>\n#include <libnsfb.h>\n#include \"netsurf/plot_style.h\"\n#include \"framebuffer/gui.h\"\n#include \"framebuffer/fbtk.h\"\n\nstatic uint8_t leer[4];\n\n");
    for b in LEERE_BILDER {
        t += &format!("struct fbtk_bitmap {b} = {{ .width = 1, .height = 1, .pixdata = leer }};\n");
    }
    let datei = ziel.join("leere_bilder.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("leere_bilder.c");
    }
    datei
}

/// Wie `kopie_mit`, Datei `rel` unter dem Ordner `wurzel` (z. B. libcss).
fn kopie_aus(wurzel: &Path, ziel: &Path, rel: &str, name: &str, ersetzungen: &[(&str, &str)]) -> PathBuf {
    let quelle = wurzel.join(rel);
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).unwrap_or_else(|_| panic!("{rel}")).replace("\r\n", "\n");
    for (alt, neu) in ersetzungen {
        assert_eq!(t.matches(alt).count(), 1, "{rel}: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (kopie_mit) aus {rel}. */\n{t}");
    let datei = ziel.join(name);
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect(name);
    }
    datei
}

/// `counter-reset`/`counter-increment` (Träger für das Raster, c/raster.c):
/// libcss behandelte gesetzte Zähler wie geerbte und hielt zwei Stile für
/// gleich, sobald ihr erster Zähler gleich war.
///
/// `utils.c`: Farben mit Deckkraft (`#0000`, `#11223344`); die Angabe fiel sonst
/// ganz weg.
fn css_zaehler_kopien(libcss: &Path, ziel: &Path) -> [PathBuf; 4] {
    [
        // `grid-row-start` oder `-end` allein, wie bei den Spalten (helpers.c)
        kopie_aus(
            libcss,
            ziel,
            "src/select/properties/clip.c",
            "clip.c",
            &[(
                "\t\treturn set_clip(state->computed, value, &rect);\n",
                "\t\tcss_computed_clip_rect alt;\n\
                 \t\tif (value == CSS_CLIP_RECT && (rect.left == INTTOFIX(-7777) || rect.left == INTTOFIX(-7778))) {\n\
                 \t\t\tif (get_clip(state->computed, &alt) == CSS_CLIP_RECT) {\n\
                 \t\t\t\tif (rect.left == INTTOFIX(-7777))\n\
                 \t\t\t\t\trect.right = alt.right;\n\
                 \t\t\t\telse\n\
                 \t\t\t\t\trect.top = alt.top;\n\
                 \t\t\t\tif (rect.bottom == 0)\n\
                 \t\t\t\t\trect.bottom = alt.bottom;\n\
                 \t\t\t}\n\
                 \t\t\trect.left = 0;\n\
                 \t\t}\n\
                 \t\treturn set_clip(state->computed, value, &rect);\n",
            )],
        ),
        kopie_aus(
            libcss,
            ziel,
            "src/parse/properties/utils.c",
            "css_utils.c",
            &[
                ("\tsize_t len = lwc_string_length(data);\n\tconst char *input = lwc_string_data(data);\n\n\tif (len == 3 &&\tisHex(input[0])", "\tsize_t len = lwc_string_length(data);\n\tconst char *input = lwc_string_data(data);\n\n\tif (len == 4 && isHex(input[3])) {\n\t\ta = charToHex(input[3]) * 17;\n\t\tlen = 3;\n\t} else if (len == 8 && isHex(input[6]) && isHex(input[7])) {\n\t\ta = charToHex(input[6]) << 4 | charToHex(input[7]);\n\t\tlen = 6;\n\t}\n\tif (len == 3 &&\tisHex(input[0])"),
            ],
        ),
        kopie_aus(
            libcss,
            ziel,
            "src/select/properties/helpers.c",
            "helpers.c",
            &[(
                "\t\tcase COUNTER_INCREMENT_NAMED:\n\t\t{\n\t\t\tuint32_t v = getValue(opv);\n",
                "\t\tcase COUNTER_INCREMENT_NAMED:\n\t\t{\n\t\t\tuint32_t v = getValue(opv);\n\t\t\tvalue = CSS_COUNTER_INCREMENT_NAMED;\n",
            ),
            ("css_error css__cascade_counter_increment_reset(uint32_t opv, css_style *style,\n",
             "/* ESP32-OS: `grid-column-start` oder `-end` allein („ns-teil 0“, „ns-teil 1“,\n\
                  * c/css_vorbereitung.c, lage()) ersetzt nur seine Linie; der Rest eines\n\
                  * früheren `grid-column` gilt weiter. */\n\
                 static bool ns_heisst(lwc_string *s, const char *name)\n\
                 {\n\
                 \treturn lwc_string_length(s) == strlen(name) && memcmp(lwc_string_data(s), name, strlen(name)) == 0;\n\
                 }\n\
                 \n\
                 static css_error ns_teil(const css_computed_style *stil, css_computed_counter **neu, uint32_t *n)\n\
                 {\n\
                 \tconst css_computed_counter *alt = NULL;\n\
                 \tcss_computed_counter *z;\n\
                 \tuint32_t k = 0, i, j = 0;\n\
                 \tbool ende, breit = false;\n\
                 \tif (*n == 0 || !ns_heisst((*neu)[0].name, \"ns-teil\"))\n\
                 \t\treturn CSS_OK;\n\
                 \tende = (*neu)[0].value != 0;\n\
                 \tfor (i = 1; i < *n; i++)\n\
                 \t\tbreit = breit || ns_heisst((*neu)[i].name, \"breit\");\n\
                 \tif (get_counter_increment(stil, &alt) == CSS_COUNTER_INCREMENT_NAMED && alt != NULL)\n\
                 \t\twhile (alt[k].name != NULL)\n\
                 \t\t\tk++;\n\
                 \tz = malloc((k + *n) * sizeof(*z));\n\
                 \tif (z == NULL)\n\
                 \t\treturn CSS_NOMEM;\n\
                 \tfor (i = 0; i < k; i++) {\n\
                 \t\tconst char *s = lwc_string_data(alt[i].name);\n\
                 \t\tif (!ns_heisst(alt[i].name, ende ? \"bis\" : \"ab\") && !(breit && ns_heisst(alt[i].name, \"breit\")) && strncmp(s, ende ? \"w-\" : \"v-\", 2) != 0)\n\
                 \t\t\tz[j++] = alt[i];\n\
                 \t}\n\
                 \tfor (i = 1; i < *n; i++)\n\
                 \t\tz[j++] = (*neu)[i];\n\
                 \tz[j].name = NULL;\n\
                 \tz[j].value = 0;\n\
                 \tfree(*neu);\n\
                 \t*neu = z;\n\
                 \t*n = j;\n\
                 \treturn CSS_OK;\n\
                 }\n\
                 \n\
                 css_error css__cascade_counter_increment_reset(uint32_t opv, css_style *style,\n"),
            ("\t\tcss_error error;\n\n\t\terror = fun(state->computed, value, counters);\n\t\tif (error != CSS_OK && n_counters > 0)\n",
             "\t\tcss_error error = ns_teil(state->computed, &counters, &n_counters);\n\n\t\tif (error == CSS_OK && n_counters == 0 && counters != NULL) {\n\t\t\tfree(counters);\n\t\t\tcounters = NULL;\n\t\t}\n\t\tif (error == CSS_OK)\n\t\t\terror = fun(state->computed, value, counters);\n\t\tif (error != CSS_OK && n_counters > 0)\n"),
            // `orphans` (Unschärfe der Schatten, c/ecken.c) und `widows`
            // (`filter: invert()`): Die Zahl galt immer als geerbt, und sie
            // steht im Bytecode als Festkommazahl
            (
                "\t\tcss_error (*fun)(css_computed_style *, uint8_t, css_fixed))\n{\n\tuint16_t value = 0;\n\tcss_fixed length = 0;\n\n\t/** \\todo values */\n\n\tif (hasFlagValue(opv) == false) {\n\t\tvalue = 0;\n\t\tlength = *((css_fixed *) style->bytecode);\n",
                "\t\tcss_error (*fun)(css_computed_style *, uint8_t, css_fixed))\n{\n\tuint16_t value = 0;\n\tcss_fixed length = 0;\n\n\t/** \\todo values */\n\n\tif (hasFlagValue(opv) == false) {\n\t\tvalue = CSS_WIDOWS_SET;\n\t\tlength = FIXTOINT(*((css_fixed *) style->bytecode));\n",
            )],
        ),
        kopie_aus(
            libcss,
            ziel,
            "src/select/arena.c",
            "arena.c",
            &[(
                "\tif (a->value == b->value &&\n\t\t\tlwc_string_isequal(a->name, b->name,\n\t\t\t\t\t&match) == lwc_error_ok &&\n\t\t\tmatch == true) {\n\t\treturn true;\n\t}\n\n\treturn false;\n",
                "\tfor (; a->name != NULL && b->name != NULL; a++, b++)\n\
                 \t\tif (a->value != b->value ||\n\
                 \t\t    lwc_string_isequal(a->name, b->name, &match) != lwc_error_ok || !match)\n\
                 \t\t\treturn false;\n\
                 \n\
                 \treturn a->name == b->name;\n",
            )],
        ),
    ]
}

/// libhubbub `src/treebuilder/in_body.c` als geprüfte Kopie (K264): `<source>`
/// und `<track>` haben keinen Inhalt. Hubbub kennt sie nicht und liess sie
/// offen: `</video>` und `</picture>` schlossen dann nur sie, und der Rest der
/// Seite lag im Video.
fn hubbub_leere_kopie(hubbub: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        hubbub,
        ziel,
        "src/treebuilder/in_body.c",
        "in_body.c",
        &[(
            "\terr = reconstruct_active_formatting_list(treebuilder);\n\tif (err != HUBBUB_OK)\n\t\treturn err;\n\n\treturn insert_element(treebuilder, &token->data.tag, true);\n}\n\n/**\n * Process a body end tag as if in \"in body\"\n",
            "\tconst hubbub_string *ns_name = &token->data.tag.name;\n\tconst bool ns_leer = (ns_name->len == 6 && memcmp(ns_name->ptr, \"source\", 6) == 0) ||\n\t\t\t     (ns_name->len == 5 && memcmp(ns_name->ptr, \"track\", 5) == 0);\n\n\terr = reconstruct_active_formatting_list(treebuilder);\n\tif (err != HUBBUB_OK)\n\t\treturn err;\n\n\treturn insert_element(treebuilder, &token->data.tag, !ns_leer);\n}\n\n/**\n * Process a body end tag as if in \"in body\"\n",
        )],
    )
}

/// `libparserutils/src/input/filter.c` als geprüfte Kopie: Der Text geht in
/// Stücken zu 64 Zeichen durch. Blieb am Ende genau eines übrig, behielt es
/// der Umwandler – ein style-Attribut mit 65 Zeichen verlor so seine letzte
/// Angabe. Und gültiger Text (fast alles) geht von UTF-8 nach UTF-8 am Stück
/// statt Zeichen für Zeichen durch zwei Umwandler.
fn eingabefilter_kopie(parserutils: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        parserutils,
        ziel,
        "src/input/filter.c",
        "filter.c",
        &[
            ("#else\n\tif (input->leftover) {\n", "#else\n\tbool rest = input->leftover;\n\tconst bool utf8 = input->read_codec->mibenum == 106 && input->write_codec->mibenum == 106;\n\tif (input->leftover) {\n"),
            (
                "\twhile (*len > 0) {\n\t\tparserutils_error read_error, write_error;\n",
                "\twhile (*len > 0 || rest) {\n\t\tparserutils_error read_error, write_error;\n\t\tconst uint8_t *vorher = *data;\n\t\tsize_t teil = *len, danach;\n\t\tint z5;\n",
            ),
            (
                "\t\tuint8_t *pivot = (uint8_t *) input->pivot_buf;\n\n\t\tread_error = parserutils_charset_codec_decode(input->read_codec,\n",
                "\t\tuint8_t *pivot = (uint8_t *) input->pivot_buf;\n\n\t\tif (utf8) {\n\t\t\tif (!rest && input->offen == 0) {\n\t\t\t\tconst size_t max = *len < *outlen ? *len : *outlen;\n\t\t\t\tsize_t m = 0, z;\n\n\t\t\t\twhile (m < max) {\n\t\t\t\t\tif (vorher[m] < 0x80) {\n\t\t\t\t\t\tm++;\n\t\t\t\t\t\tcontinue;\n\t\t\t\t\t}\n\t\t\t\t\tz = ns_zeichen(vorher + m, max - m);\n\t\t\t\t\tif (z == 0)\n\t\t\t\t\t\tbreak;\n\t\t\t\t\tm += z;\n\t\t\t\t}\n\t\t\t\tmemcpy(*output, vorher, m);\n\t\t\t\t*output += m;\n\t\t\t\t*outlen -= m;\n\t\t\t\tvorher = *data += m;\n\t\t\t\tif ((*len -= m) == 0)\n\t\t\t\t\tbreak;\n\t\t\t\tif (*outlen == 0)\n\t\t\t\t\treturn PARSERUTILS_NOMEM;\n\t\t\t}\n\t\t\t/* Der Rest durch den Umwandler, bis nichts mehr angefangen sein kann */\n\t\t\tz5 = NS_LAENGSTES;\n\t\t\tfor (teil = 0; teil < *len && z5 > 0; teil++)\n\t\t\t\tz5 = vorher[teil] >= 0x80 ? NS_LAENGSTES : z5 - 1;\n\t\t}\n\t\tdanach = *len - teil;\n\t\t*len = teil;\n\t\tread_error = parserutils_charset_codec_decode(input->read_codec,\n",
            ),
            (
                "\t\tpivot = (uint8_t *) input->pivot_buf;\n\t\tpivot_len = sizeof(input->pivot_buf) - pivot_len;\n",
                "\t\t*len += danach;\n\t\tfor (; vorher < *data; vorher++)\n\t\t\tinput->offen = *vorher >= 0x80 ? NS_LAENGSTES : input->offen > 0 ? input->offen - 1 : 0;\n\t\trest = read_error == PARSERUTILS_NOMEM;\n\t\tpivot = (uint8_t *) input->pivot_buf;\n\t\tpivot_len = sizeof(input->pivot_buf) - pivot_len;\n",
            ),
            (
                "#include \"input/filter.h\"\n",
                "#include \"input/filter.h\"\n#include \"charset/codecs/codec_impl.h\"\n\n/* ESP32-OS: Der Umwandler hält von einem unfertigen Zeichen höchstens so viele\n * Bytes zurück (auch falsche: 0xE4 und danach Buchstaben) */\n#define NS_LAENGSTES 6\n\n/* Länge des Zeichens bei `p`, wenn es sicher gültig ist; 0: der Umwandler\n * entscheidet (seltene, falsche und abgeschnittene) */\nstatic inline size_t ns_zeichen(const uint8_t *p, size_t n)\n{\n\tif (n >= 2 && p[0] >= 0xC2 && p[0] <= 0xDF && (p[1] & 0xC0) == 0x80)\n\t\treturn 2;\n\tif (n >= 3 && ((p[0] >= 0xE1 && p[0] <= 0xEC) || p[0] == 0xEE) && (p[1] & 0xC0) == 0x80 && (p[2] & 0xC0) == 0x80)\n\t\treturn 3;\n\tif (n >= 4 && p[0] == 0xF0 && p[1] >= 0x90 && p[1] <= 0xBF && (p[2] & 0xC0) == 0x80 && (p[3] & 0xC0) == 0x80)\n\t\treturn 4;\n\treturn 0;\n}\n",
            ),
            (
                "\tbool leftover;\t\t\t/**< Data remains from last call */\n",
                "\tbool leftover;\t\t\t/**< Data remains from last call */\n\tuint8_t offen;\t\t\t/**< ESP32-OS: so viele Bytes noch, bis kein Zeichen mehr angefangen ist */\n",
            ),
            (
                "\t/* Clear pivot buffer leftovers */\n\tinput->pivot_left = NULL;\n",
                "\tinput->offen = 0;\n\t/* Clear pivot buffer leftovers */\n\tinput->pivot_left = NULL;\n",
            ),
            (
                "\tinput->read_codec = NULL;\n\tinput->write_codec = NULL;\n#endif\n\n\tinput->settings.encoding = 0;\n",
                "\tinput->read_codec = NULL;\n\tinput->write_codec = NULL;\n\tinput->offen = 0;\n#endif\n\n\tinput->settings.encoding = 0;\n",
            ),
        ],
    )
}

/// `libparserutils/src/charset/aliases.c` mit gekürzter Namenliste: Sie kennt
/// 262 Zeichensätze, lesen kann die Bibliothek rund 30 davon. Die übrigen Namen
/// belegten 20 KB; ein unbekannter gilt wie bisher als Windows-1252.
fn zeichensatz_kopie(parserutils: &Path, ziel: &Path) -> PathBuf {
    let rel = "src/charset/aliases.inc";
    println!("cargo:rerun-if-changed={}", parserutils.join(rel).display());
    let t = std::fs::read_to_string(parserutils.join(rel)).expect(rel).replace("\r\n", "\n");
    // Zeilen der beiden Tabellen: `{ Nummer, Länge, "Name" },` und
    // `{ Länge, "Name", &canonical_charset_names[Stelle] },`
    let eintrag = |z: &str| z.strip_prefix("\t{ ")?.strip_suffix(" },").map(str::to_string);
    let (mut saetze, mut namen, mut neu, mut stelle) = (String::new(), String::new(), Vec::new(), 0);
    for z in t.lines().filter_map(eintrag) {
        if let Some((name, alt)) = z.split_once(", &canonical_charset_names[") {
            if let Some(i) = neu[alt.trim_end_matches(']').parse::<usize>().expect(rel)] {
                namen += &format!("\t{{ {name}, &canonical_charset_names[{i}] }},\n");
            }
            continue;
        }
        let nummer: u32 = z.split(',').next().and_then(|n| n.parse().ok()).expect(rel);
        // US-ASCII, ISO 8859, UTF-8/16/32 (diese erkennt libhubbub, um sie
        // abzulehnen) und Windows-1250 bis 1258
        let bleibt = matches!(nummer, 3..=13 | 106 | 109..=112 | 1013..=1015 | 1017..=1019 | 2250..=2258 | 4014);
        neu.push(bleibt.then_some(stelle));
        if bleibt {
            saetze += &format!("\t{{ {z} }},\n");
            stelle += 1;
        }
    }
    assert_eq!((neu.len(), stelle), (262, 32), "{rel}");
    let unicode = t.lines().find(|z| z.starts_with("#define MIBENUM_IS_UNICODE(x) ")).expect(rel);
    let ordner = ziel.join("zeichensatz");
    let kopie = kopie_aus(parserutils, &ordner, "src/charset/aliases.c", "aliases.c", &[]);
    let t = format!(
        "/* Erzeugt von esp32/netsurf/build.rs (zeichensatz_kopie) aus {rel}. */\n\
         static parserutils_charset_aliases_canon canonical_charset_names[] = {{\n{saetze}}};\n\n\
         static const uint16_t charset_aliases_canon_count = {stelle};\n\n\
         typedef struct {{\n\tuint16_t name_len;\n\tconst char *name;\n\tparserutils_charset_aliases_canon *canon;\n}} parserutils_charset_aliases_alias;\n\n\
         static parserutils_charset_aliases_alias charset_aliases[] = {{\n{namen}}};\n\n\
         static const uint16_t charset_aliases_count = {};\n\n{unicode}\n",
        namen.lines().count()
    );
    let datei = ordner.join("aliases.inc");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect(rel);
    }
    kopie
}

/// `libcss/src/select/unit.c` als geprüfte Kopie:
/// - `vh` rechnete mit der Breite des Fensters und `vw` mit der Höhe. Auf dem
///   breiten Schirm wurde ein Abschnitt mit `100vh` so fast doppelt so hoch
///   wie das Fenster.
/// - `rem` galt nie weniger als die kleinste Schrift: Bei Seiten mit
///   `html { font-size: 62.5% }` war jedes Mass zu gross.
/// - Gerundet wurde das Hundertstel statt der Länge: `100vw` war bei 640
///   Punkten nur 600 breit.
/// - `em` in `@media` sind 16 Punkte (gerechnet wurde mit 17).
fn css_einheiten_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        libcss,
        ziel,
        "src/select/unit.c",
        "unit.c",
        &[
            ("#include \"propget.h\"\n#include \"unit.h\"\n", "#include \"select/propget.h\"\n#include \"select/unit.h\"\n"),
            (
                "\tcase CSS_UNIT_REM:\n\t\treturn css_unit__font_size_px(\n\t\t\t\troot_style,\n\t\t\t\tfont_size_default,\n\t\t\t\tfont_size_minimum,\n",
                "\tcase CSS_UNIT_REM:\n\t\treturn css_unit__font_size_px(\n\t\t\t\troot_style,\n\t\t\t\tfont_size_default,\n\t\t\t\t0,\n",
            ),
            (
                "\tcase CSS_UNIT_VH:\n\t\treturn FDIV(viewport_width, F_100);\n\n\tcase CSS_UNIT_VW:\n\t\treturn FDIV(viewport_height, F_100);\n",
                "\tcase CSS_UNIT_VH:\n\t\treturn FDIV(viewport_height, F_100);\n\n\tcase CSS_UNIT_VW:\n\t\treturn FDIV(viewport_width, F_100);\n",
            ),
            (
                "/* Exported function, documented in unit.h. */\ncss_fixed css_unit_len2px_mq(\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n",
                "/* ESP32-OS: Länge in Hundertsteln des Fensters oder rem? */\n\
                 static bool ns_vom_fenster(css_unit unit)\n\
                 {\n\
                 \tswitch (unit) {\n\
                 \tcase CSS_UNIT_VH: case CSS_UNIT_VW: case CSS_UNIT_VI:\n\
                 \tcase CSS_UNIT_VB: case CSS_UNIT_VMIN: case CSS_UNIT_VMAX:\n\
                 \tcase CSS_UNIT_REM:\n\
                 \t\treturn true;\n\
                 \tdefault:\n\
                 \t\treturn false;\n\
                 \t}\n\
                 }\n\n\
                 /* … auf ganze Punkte gerundet erst am Schluss */\n\
                 static css_fixed ns_fenster_laenge(const css_computed_style *style, const css_unit_ctx *ctx, css_fixed length, css_unit unit, css_fixed dpi)\n\
                 {\n\
                 \tcss_fixed je = css_unit__px_per_unit(ctx->measure, style, ctx->root_style, ctx->font_size_default,\n\
                 \t\t\tctx->font_size_minimum, ctx->viewport_height, ctx->viewport_width, unit, ctx->pw);\n\
                 \treturn TRUNCATEFIX(css_unit_css2device_px(FMUL(length, je), dpi) + F_0_5);\n\
                 }\n\n\
                 /* Exported function, documented in unit.h. */\ncss_fixed css_unit_len2px_mq(\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n\
                 \tif (unit == CSS_UNIT_EM || unit == CSS_UNIT_REM)\n\t\treturn FMUL(length, INTTOFIX(16));\n",
            ),
            (
                "css_fixed css_unit_len2css_px(\n\t\tconst css_computed_style *style,\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n",
                "css_fixed css_unit_len2css_px(\n\t\tconst css_computed_style *style,\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n\tif (ns_vom_fenster(unit))\n\t\treturn ns_fenster_laenge(style, ctx, length, unit, F_96);\n",
            ),
            (
                "css_fixed css_unit_len2device_px(\n\t\tconst css_computed_style *style,\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n",
                "css_fixed css_unit_len2device_px(\n\t\tconst css_computed_style *style,\n\t\tconst css_unit_ctx *ctx,\n\t\tconst css_fixed length,\n\t\tconst css_unit unit)\n{\n\tif (ns_vom_fenster(unit))\n\t\treturn ns_fenster_laenge(style, ctx, length, unit, ctx->device_dpi);\n",
            ),
        ],
    )
}

/// `libcss/src/select/select.c` als geprüfte Kopie (Extremtest 07.12.,
/// Browser-Abstürze am Board): Der Auswahlzustand eines Knotens leiht sich
/// den Bloom-Filter des Elternknotens (`css__get_parent_bloom`), bis
/// `css__set_node_data` ihn durch den eigenen ersetzt. Scheiterte die
/// Auswahl dazwischen (Speichermangel), gab das Aufräumen
/// (`css_select__finalise_selection_state`) den geliehenen Filter frei – der
/// Elternknoten behielt den Zeiger, las danach freigegebenen Speicher und
/// gab ihn beim Löschen ein zweites Mal frei. Zwei Ersetzungen:
/// - Hat der Elternknoten Knotendaten ohne Filter, gehört ihm der neu
///   angelegte (gesättigte) Filter (vorher gehörte er niemandem und ging
///   verloren) – so ist der geliehene Filter immer fremd (Elternknoten oder
///   statisch).
/// - Das Aufräumen gibt den geliehenen Filter nicht frei.
///
/// Dazu weniger Arbeit je Element: Ob ein Verweis besucht ist (Adresse
/// auflösen, im Verlauf suchen), wird einmal statt bei jeder Regel mit
/// `:visited` geprüft; `:first-child` und Verwandte zählen nicht mehr alle
/// Geschwister (-1 heisst „nur, ob es welche gibt“, siehe
/// [`css_select_kopie`]).
fn css_auswahl_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        libcss,
        ziel,
        "src/select/select.c",
        "css_select_select.c",
        &[
            // getComputedStyle() fragt mitten im Skript: Filter und Stile vom
            // letzten Umbruch kennen die neuen Klassen noch nicht
            (
                "static css_error css__get_parent_bloom(void *parent,\n\t\tcss_select_handler *handler, void *pw,\n\t\tcss_bloom **parent_bloom)\n{\n\tstruct css_node_data *node_data = NULL;\n\tcss_bloom *bloom = NULL;\n\tcss_error error;\n",
                "bool ns_css_frisch;\nstatic css_error css__get_parent_bloom(void *parent,\n\t\tcss_select_handler *handler, void *pw,\n\t\tcss_bloom **parent_bloom)\n{\n\tstruct css_node_data *node_data = NULL;\n\tcss_bloom *bloom = NULL;\n\tcss_error error;\n\n\tif (ns_css_frisch) {\n\t\tstatic css_bloom voll[CSS_BLOOM_SIZE];\n\t\tmemset(voll, 0xff, sizeof voll);\n\t\t*parent_bloom = voll;\n\t\treturn CSS_OK;\n\t}\n",
            ),
            (
                "\t*sharable_node_data = NULL;\n\n\t/* TODO: move this test to caller? */\n",
                "\t*sharable_node_data = NULL;\n\tif (ns_css_frisch)\n\t\treturn CSS_OK;\n\n\t/* TODO: move this test to caller? */\n",
            ),
            (
                "\terror = css__set_node_data(node, &state, handler, pw);\n",
                "\terror = ns_css_frisch ? CSS_OK : css__set_node_data(node, &state, handler, pw);\n",
            ),
            // K266: Farben aus eigenen Eigenschaften nach dem Ort (css_vorbereitung.c)
            (
                "		error = css__arena_intern_style(&state.results->styles[j]);\n		if (error != CSS_OK) {\n			goto cleanup;\n",
                "		{\n			struct css_computed_style_i *const f = &state.results->styles[j]->i;\n			ns_farbe_am_ort(&f->color, node, handler, pw);\n			ns_farbe_am_ort(&f->background_color, node, handler, pw);\n			ns_farbe_am_ort(&f->border_top_color, node, handler, pw);\n			ns_farbe_am_ort(&f->border_right_color, node, handler, pw);\n			ns_farbe_am_ort(&f->border_bottom_color, node, handler, pw);\n			ns_farbe_am_ort(&f->border_left_color, node, handler, pw);\n		}\n		error = css__arena_intern_style(&state.results->styles[j]);\n		if (error != CSS_OK) {\n			goto cleanup;\n",
            ),
            (
                "css_error css_select_style(css_select_ctx *ctx, void *node,\n",
                "void ns_farbe_am_ort(uint32_t *farbe, void *knoten, css_select_handler *h, void *pw);\ncss_error css_select_style(css_select_ctx *ctx, void *node,\n",
            ),
            (
                "				/* Set parent node bloom filter */
				error = handler->set_libcss_node_data(pw,
						parent, node_data);
				if (error != CSS_OK) {
					css__destroy_node_data(node_data);
					return error;
				}
			}
		} else {",
                "				/* Set parent node bloom filter */
				error = handler->set_libcss_node_data(pw,
						parent, node_data);
				if (error != CSS_OK) {
					css__destroy_node_data(node_data);
					return error;
				}
			} else {
				/* ESP32-OS (Extremtest 07.12.): der Elternknoten hat
				 * Knotendaten ohne Filter – ihm gehört der neue Filter,
				 * der Auswahlzustand leiht ihn nur */
				node_data->bloom = bloom;
			}
		} else {",
            ),
            (
                "	if (state->node_data != NULL) {
		css__destroy_node_data(state->node_data);
	}",
                "	if (state->node_data != NULL) {
		/* ESP32-OS (Extremtest 07.12.): bis css__set_node_data ist der
		 * Filter geliehen (Elternknoten oder statisch) – nicht freigeben */
		state->node_data->bloom = NULL;
		css__destroy_node_data(state->node_data);
	}",
            ),
            (
                "static css_error css__create_node_bloom(\n",
                "/* ESP32-OS: css_select_hash.c */\nlwc_hash ns_klein_hash(const lwc_string *s);\n\nstatic css_error css__create_node_bloom(\n",
            ),
            (
                "\t\tif (lwc_string_caseless_hash_value(state->id,\n\t\t\t\t&hash) != lwc_error_ok) {\n\t\t\terror = CSS_NOMEM;\n\t\t\tgoto cleanup;\n\t\t}\n\t\tcss_bloom_add_hash(bloom, hash);\n",
                "\t\tcss_bloom_add_hash(bloom, ns_klein_hash(state->id));\n",
            ),
            (
                "\twhile (true) {\n\t\tvoid *share_candidate_node;\n",
                "\t/* ESP32-OS: Kann keins der letzten acht seinen Stil geben, dann die davor\n\t * auch nicht: sonst kosten lange Listen im Quadrat */\n\tfor (int noch = 8; noch > 0; noch--) {\n\t\tvoid *share_candidate_node;\n",
            ),
            (
                "ctx->str.first_child) {\n\t\t\tint32_t num_before = 0;\n",
                "ctx->str.first_child) {\n\t\t\tint32_t num_before = -1;\n",
            ),
            (
                "ctx->str.last_child) {\n\t\t\tint32_t num_after = 0;\n",
                "ctx->str.last_child) {\n\t\t\tint32_t num_after = -1;\n",
            ),
            (
                "ctx->str.first_of_type) {\n\t\t\tint32_t num_before = 0;\n",
                "ctx->str.first_of_type) {\n\t\t\tint32_t num_before = -1;\n",
            ),
            (
                "ctx->str.last_of_type) {\n\t\t\tint32_t num_after = 0;\n",
                "ctx->str.last_of_type) {\n\t\t\tint32_t num_after = -1;\n",
            ),
            (
                "ctx->str.only_child) {\n\t\t\tint32_t num_before = 0, num_after = 0;\n",
                "ctx->str.only_child) {\n\t\t\tint32_t num_before = -1, num_after = -1;\n",
            ),
            (
                "ctx->str.only_of_type) {\n\t\t\tint32_t num_before = 0, num_after = 0;\n",
                "ctx->str.only_of_type) {\n\t\t\tint32_t num_before = -1, num_after = -1;\n",
            ),
            (
                "\t\t\t*match = is_root;\n",
                "\t\t\t*match = is_root;\n\t\t\t/* ESP32-OS: gilt für kein Geschwister, steht\n\t\t\t * dem Teilen also nicht im Weg */\n\t\t\tflags = CSS_NODE_FLAGS_NONE;\n",
            ),
            (
                "\t\t\terror = state->handler->node_is_visited(state->pw,\n\t\t\t\t\tnode, match);\n",
                "\t\t\t/* ESP32-OS: steht für den gewählten Knoten schon fest */\n\t\t\tif (node == state->node)\n\t\t\t\t*match = (state->node_data->flags &\n\t\t\t\t\tCSS_NODE_FLAGS_PSEUDO_CLASS_VISITED) != 0;\n\t\t\telse\n\t\t\t\terror = state->handler->node_is_visited(\n\t\t\t\t\t\tstate->pw, node, match);\n",
            ),
        ],
    )
}

/// `libcss/src/select/hash.c` als geprüfte Kopie: Zu jeder `id` mit
/// Grossbuchstaben entstand eine zweite Zeichenkette in Kleinschrift, nur für
/// den Streuwert. Manche Seiten geben jedem Element eine eigene `id`.
fn css_hash_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        libcss,
        ziel,
        "src/select/hash.c",
        "css_select_hash.c",
        &[
            (
                "/* Get case insensitive hash value for a name.\n",
                "/* ESP32-OS: Streuwert der Kleinschrift, ohne sie anzulegen */\nlwc_hash ns_klein_hash(const lwc_string *s);\nlwc_hash ns_klein_hash(const lwc_string *s)\n{\n\tconst char *p = lwc_string_data(s), *e = p + lwc_string_length(s);\n\tlwc_hash z = 0x811c9dc5;\n\n\tif (s->insensitive != NULL)\n\t\treturn s->insensitive->hash;\n\tfor (; p < e; p++) {\n\t\tconst char c = *p >= 'A' && *p <= 'Z' ? *p + 'a' - 'A' : *p;\n\t\tz = (z * 0x01000193) ^ c;\n\t}\n\treturn z;\n}\n\n/* Get case insensitive hash value for a name.\n",
            ),
            (
                "\tif (lwc_string_caseless_hash_value(req->id,\n\t\t\t&id_hash) != lwc_error_ok) {\n\t\treturn CSS_NOMEM;\n\t}\n",
                "\tid_hash = ns_klein_hash(req->id);\n",
            ),
            (
                "\t\t\tif (n != NULL) {\n\t\t\t\tlerror = lwc_string_isequal(\n\t\t\t\t\t\treq->id->insensitive,\n\t\t\t\t\t\tn->insensitive, &match);\n",
                "\t\t\tif (n != NULL && n->insensitive->hash == id_hash) {\n\t\t\t\tlerror = lwc_string_caseless_isequal(\n\t\t\t\t\t\treq->id, n, &match);\n",
            ),
            (
                "\thash_entry universal;\n\n\tsize_t hash_size;\n};\n",
                "\thash_entry universal;\n\n\tsize_t hash_size;\n\n\t/* ESP32-OS: wo die letzte Regel eines Rangs in ihre Kette kam. Die Regeln\n\t * kommen der Reihe nach, jede lief sonst die ganze Kette ab. */\n\tstruct {\n\t\thash_entry *head, *letzter;\n\t} merker[16];\n};\n",
            ),
            (
                "\t\t/* Find place to insert entry */\n\t\tdo {\n",
                "\t\tconst unsigned platz = (((uintptr_t) head >> 3) ^\n\t\t\t\tselector->specificity ^\n\t\t\t\t(selector->specificity >> 8)) & 15;\n\t\tif (ctx->merker[platz].head == head) {\n\t\t\thash_entry *l = ctx->merker[platz].letzter;\n\t\t\tif (l->sel->specificity < selector->specificity ||\n\t\t\t\t\t(l->sel->specificity == selector->specificity &&\n\t\t\t\t\tl->sel->rule->index <= selector->rule->index))\n\t\t\t\tsearch = l;\n\t\t}\n\n\t\t/* Find place to insert entry */\n\t\tdo {\n",
            ),
            (
                "\t\tentry->sel = selector;\n\t\t_chain_bloom_generate(selector, entry->sel_chain_bloom);\n",
                "\t\tentry->sel = selector;\n\t\t_chain_bloom_generate(selector, entry->sel_chain_bloom);\n\t\tctx->merker[platz].head = head;\n\t\tctx->merker[platz].letzter = entry;\n",
            ),
            (
                "\tif (search == NULL)\n\t\treturn CSS_INVALID;\n\n\tif (prev == NULL) {\n",
                "\tif (search == NULL)\n\t\treturn CSS_INVALID;\n\n\tmemset(ctx->merker, 0, sizeof(ctx->merker));\n\n\tif (prev == NULL) {\n",
            ),
        ],
    )
}

/// `libcss/src/parse/mq.c` als geprüfte Kopie: Eine Bedingung, die libcss
/// nicht kennt, kam als leerer Zeiger zurück (Absturz bei der Auswahl), und
/// nach einem ungültigen Teil galt der Rest der Liste nicht mehr.
/// `(width >= 10px)` verglich mit dem Namen statt mit der Zahl, und
/// `(min-width: 0)` ohne Einheit galt nie (zvv.ch: die ganze Fassung für
/// schmale Fenster fehlte).
fn css_medien_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        libcss,
        ziel,
        "src/parse/mq.c",
        "css_mq.c",
        &[
            ("\t*cond_or_feature = NULL;\n\treturn CSS_OK;\n", "\treturn CSS_INVALID;\n"),
            (
                "\t\t\t\ttoken->idata, false, &num_len);\n\t} else if",
                "\t\t\t\ttoken->idata, false, &num_len);\n\t\tif (value->data.num_or_ratio == 0) {\n\t\t\tvalue->type = CSS_MQ_VALUE_TYPE_DIM;\n\t\t\tvalue->data.dim.len = 0;\n\t\t\tvalue->data.dim.unit = UNIT_PX;\n\t\t}\n\t} else if",
            ),
            ("mq_populate_value(&result->value, name_or_value)", "mq_populate_value(&result->value, name_first ? value_or_name : name_or_value)"),
            (
                "\t\tif (op == CSS_MQ_FEATURE_OP_LT) {\n\t\t\top = CSS_MQ_FEATURE_OP_GTE;\n\t\t} else if (op == CSS_MQ_FEATURE_OP_LTE) {\n\t\t\top = CSS_MQ_FEATURE_OP_GT;\n\t\t} else if (op == CSS_MQ_FEATURE_OP_GT) {\n\t\t\top = CSS_MQ_FEATURE_OP_LTE;\n\t\t} else if (op == CSS_MQ_FEATURE_OP_GTE) {\n\t\t\top = CSS_MQ_FEATURE_OP_LT;\n\t\t}\n",
                "\t\top = op == CSS_MQ_FEATURE_OP_LT ? CSS_MQ_FEATURE_OP_GT : op == CSS_MQ_FEATURE_OP_LTE ? CSS_MQ_FEATURE_OP_GTE :\n\t\t     op == CSS_MQ_FEATURE_OP_GT ? CSS_MQ_FEATURE_OP_LT : op == CSS_MQ_FEATURE_OP_GTE ? CSS_MQ_FEATURE_OP_LTE : op;\n",
            ),
            (
                "\t\tcss_mq_query *query = NULL;\n\n",
                "\t\tcss_mq_query *query = NULL;\n\
                 \t\tconst int32_t anfang = *ctx;\n\
                 \n",
            ),
            (
                "\t\t\terror = css__mq_parse__create_not_all(&query);\n",
                "\t\t\tint offen = 0;\n\
                 \t\t\terror = css__mq_parse__create_not_all(&query);\n\
                 \t\t\tfor (*ctx = anfang; (token = parserutils_vector_peek(vector, *ctx)) != NULL; parserutils_vector_iterate(vector, ctx)) {\n\
                 \t\t\t\tif (offen == 0 && tokenIsChar(token, ','))\n\
                 \t\t\t\t\tbreak;\n\
                 \t\t\t\toffen += tokenIsChar(token, '(') || token->type == CSS_TOKEN_FUNCTION;\n\
                 \t\t\t\toffen -= tokenIsChar(token, ')');\n\
                 \t\t\t}\n",
            ),
        ],
    )
}

/// `libcss/src/stylesheet.c` als geprüfte Kopie: Ein style-Attribut geht
/// jeder Schicht vor (css_sprache_kopie).
/// `stroke-opacity` trägt `z-index` (ns_ebene() in c/raster.c): Werte über 1
/// bleiben.
fn css_ebene_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(libcss, ziel, "src/parse/properties/stroke_opacity.c", "css_stroke_opacity.c", &[("\t\tif (num > INTTOFIX(1))\n\t\t\tnum = INTTOFIX(1);\n", "")])
}

fn css_rang_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(libcss, ziel, "src/stylesheet.c", "css_stylesheet.c", &[
        ("sel->specificity = CSS_SPECIFICITY_A;", "sel->specificity = UINT32_MAX;"),
        // Voller Speicher: eine Regel, die nicht fertig wurde
        ("\t\tlwc_string_unref(charset->encoding);\n", "\t\tif (charset->encoding != NULL)\n\t\t\tlwc_string_unref(charset->encoding);\n"),
        ("\t\tlwc_string_unref(import->url);\n", "\t\tif (import->url != NULL)\n\t\t\tlwc_string_unref(import->url);\n"),
    ])
}

/// `libcss/src/parse/parse.c` als geprüfte Kopie: Endete ein Stück aus dem
/// Netz gleich hinter einer unbekannten @-Regel oder einem verworfenen
/// Selektor, verlor die nächste Regel ihren Anfang (esphome.io).
fn css_zerleger_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    let weiter = |ende: &str| {
        let alt = format!("\t}}\n\n\t/* Consume any trailing whitespace after the {ende} */\n");
        let neu = format!("\t\tstate->substate = WS;\n\t\t/* Fall through */\n\tcase WS:\n\t\tbreak;\n{alt}");
        (alt, neu)
    };
    let (regel, satz) = (weiter("at-rule"), weiter("ruleset"));
    kopie_aus(
        libcss,
        ziel,
        "src/parse/parse.c",
        "css_parse.c",
        &[
            ("css_error parseMalformedAtRule(css_parser *parser)\n{\n\tenum { Initial = 0, Go = 1 };", "css_error parseMalformedAtRule(css_parser *parser)\n{\n\tenum { Initial = 0, Go = 1, WS = 2 };"),
            (&regel.0, &regel.1),
            ("css_error parseMalformedSelector(css_parser *parser)\n{\n\tenum { Initial = 0, Go = 1 };", "css_error parseMalformedSelector(css_parser *parser)\n{\n\tenum { Initial = 0, Go = 1, WS = 2 };"),
            (&satz.0, &satz.1),
        ],
    )
}

/// `libcss/src/parse/language.c` als geprüfte Kopie (Q3): jede verworfene
/// Deklaration an c/css_luecken.c melden – unbekannte Eigenschaft (Art 0),
/// Wert mit unbekannter Funktion wie `var()`/`calc()` (Art 1) oder sonst
/// ungültiger Wert (Art 2). So entsteht je Seite die Liste der fehlenden
/// CSS-Funktionen nach Häufigkeit.
fn css_sprache_kopie(libcss: &Path, ziel: &Path) -> PathBuf {
    kopie_aus(
        libcss,
        ziel,
        "src/parse/language.c",
        "css_language.c",
        &[
            // Rang der Schicht (`@layer`) in den obersten 5 Bit
            (
                "\tassert(selector != NULL);\n\n\terror = css__stylesheet_rule_add_selector(c->sheet, rule, selector);\n",
                "\tassert(selector != NULL);\n\n\tselector->specificity += rang_wert(c);\n\terror = css__stylesheet_rule_add_selector(c->sheet, rule, selector);\n",
            ),
            (
                "\t\terror = css__stylesheet_rule_add_selector(c->sheet, rule,\n\t\t\t\tselector);\n",
                "\t\tselector->specificity += rang_wert(c);\n\t\terror = css__stylesheet_rule_add_selector(c->sheet, rule,\n\t\t\t\tselector);\n",
            ),
            (
                "\tassert(atkeyword != NULL && atkeyword->type == CSS_TOKEN_ATKEYWORD);\n\n",
                "\tassert(atkeyword != NULL && atkeyword->type == CSS_TOKEN_ATKEYWORD);\n\
                 \n\
                 \t/* ESP32-OS: aus ebnen() (c/css_vorbereitung.c) */\n\
                 \tif (lwc_string_length(atkeyword->idata) == 7 && memcmp(lwc_string_data(atkeyword->idata), \"ns-rang\", 7) == 0) {\n\
                 \t\ttoken = parserutils_vector_iterate(vector, &ctx);\n\
                 \t\trang_von = c;\n\
                 \t\trang = token != NULL && token->type == CSS_TOKEN_NUMBER ? (uint32_t)atoi(lwc_string_data(token->idata)) & 31 : 0;\n\
                 \t\treturn CSS_INVALID;\n\
                 \t}\n\
                 \n",
            ),
            (
                "#include \"utils/utils.h\"
",
                "#include \"utils/utils.h\"

void ns_css_luecke(int art, const char *name, size_t len);

/* ESP32-OS: Schicht der nächsten Regeln (`@ns-rang`); ohne: vor allen */
#include <stdlib.h>
static const css_language *rang_von;
static uint32_t rang;
static uint32_t rang_wert(const css_language *c)
{
	return (rang_von == c && rang > 0 ? rang : 31u) << 27;
}

/* ESP32-OS Q3: verworfenen Wert melden – erste Funktion im Wert, sonst
 * die Eigenschaft */
static void luecke_wert(const css_token *property, const parserutils_vector *vector, int32_t anfang)
{
	int32_t i = anfang;
	const css_token *t;
	while ((t = parserutils_vector_iterate(vector, &i)) != NULL) {
		if (t->type == CSS_TOKEN_FUNCTION && t->idata != NULL) {
			ns_css_luecke(1, lwc_string_data(t->idata), lwc_string_length(t->idata));
			return;
		}
	}
	ns_css_luecke(2, lwc_string_data(property->idata), lwc_string_length(property->idata));
}
",
            ),
            (
                "	if (i == LAST_PROP + 1)
		return CSS_INVALID;
",
                "	if (i == LAST_PROP + 1) {
		ns_css_luecke(0, lwc_string_data(property->idata), lwc_string_length(property->idata));
		return CSS_INVALID;
	}
",
            ),
            (
                "	/* Call the handler */
	error = handler(c, vector, ctx, style);
	if (error != CSS_OK) {
",
                "	/* Call the handler */
	anfang = *ctx;
	error = handler(c, vector, ctx, style);
	if (error != CSS_OK) {
		if (error == CSS_INVALID)
			luecke_wert(property, vector, anfang);
",
            ),
            (
                "	uint8_t flags = 0;
	css_style *style = NULL;
	const css_token *token;
",
                "	uint8_t flags = 0;
	css_style *style = NULL;
	const css_token *token;
	int32_t anfang;
",
            ),
            (
                "	if (token != NULL) {
		/* Trailing junk, so discard declaration */
",
                "	if (token != NULL) {
		/* Trailing junk, so discard declaration */
		luecke_wert(property, vector, anfang);
",
            ),
        ],
    )
}

/// `content/handlers/css/css.c` als geprüfte Kopie (Q3): jedes Stylesheet
/// (Datei und `<style>`) geht durch c/css_vorbereitung.c – eigene
/// Eigenschaften, `var()`, `calc()`, `rgb()`-Schreibweise, logische
/// Eigenschaften. Teilstücke bis zur letzten vollständigen Regel, der Rest
/// beim Abschluss; verworfene Stylesheets geben ihren Rest frei.
fn css_inhalt_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/css/css.c",
        "css_inhalt.c",
        &[
            (
                "#include \"css/internal.h\"\n",
                "#include \"css/internal.h\"\n\n/* ESP32-OS Q3: c/css_vorbereitung.c */\n#include <stdlib.h>\nsize_t ns_programm_frei(void); /* netsurf/src/lib.rs */\nchar *ns_css_stueck(const void *k, const char *s, size_t n, size_t *aus_n);\nchar *ns_css_ende(const void *k, size_t *aus_n);\nvoid ns_css_vorab(const void *k, const char *s, size_t n);\nvoid ns_css_vergessen(const void *k);\nvoid ns_css_dabei(const void *k, const char *s, size_t n);\nbool ns_css_nochmal(const void *k);\n\
                 void ns_zwischendurch(void); /* c/spaet.c */\n\n\
                 /* K350: in kleinen Stücken, dazwischen wirkt das Kreuz */\n\
                 static css_error ns_css_lesen(css_stylesheet *s, const uint8_t *d, size_t n)\n{\n\
                 \tcss_error e = CSS_NEEDDATA;\n\
                 \twhile (n > 0 && (e == CSS_OK || e == CSS_NEEDDATA)) {\n\
                 \t\tsize_t m = n > 2048 ? 2048 : n;\n\
                 \t\te = css_stylesheet_append_data(s, d, m);\n\
                 \t\td += m;\n\t\tn -= m;\n\t\tns_zwischendurch();\n\t}\n\treturn e;\n}\n",
            ),
            (
                "\treturn css_stylesheet_append_data(c->sheet,\n\t\t\t(const uint8_t *) data, size);\n}\n",
                "\t/* Mehrere hundert KB am Stück brauchten beim Umschreiben ein Vielfaches davon */\n\
                 \tcss_error e = CSS_NEEDDATA;\n\tunsigned int ab, m;\n\n\
                 \tif (size > 65536)\n\t\tns_css_vorab(c, data, size);\n\
                 \tfor (ab = 0; ab < size && (e == CSS_OK || e == CSS_NEEDDATA); ab += m) {\n\
                 \t\tsize_t n;\n\t\tchar *t;\n\
                 \t\tm = size - ab > 65536 ? 32768 : size - ab;\n\
                 \t\tt = ns_css_stueck(c, data + ab, m, &n);\n\
                 \t\tif (t == NULL && n > 0)\n\t\t\te = ns_css_lesen(c->sheet, (const uint8_t *) data + ab, m);\n\
                 \t\telse\n\t\t\te = n > 0 ? ns_css_lesen(c->sheet, (const uint8_t *) t, n) : CSS_NEEDDATA;\n\
                 \t\tfree(t);\n\t}\n\tns_css_vorab(NULL, NULL, 0);\n\treturn e;\n}\n",
            ),
            (
                "\terror = css_stylesheet_data_done(c->sheet);\n",
                "\t{\n\t\t/* ESP32-OS Q3: vorbereiteter Rest des letzten Stücks */\n\t\tsize_t n;\n\t\tchar *t = ns_css_ende(c, &n);\n\t\tif (t != NULL) {\n\t\t\tif (n > 0)\n\t\t\t\t(void) ns_css_lesen(c->sheet, (const uint8_t *) t, n);\n\t\t\tfree(t);\n\t\t}\n\t}\n\terror = css_stylesheet_data_done(c->sheet);\n",
            ),
            // Eigene Eigenschaften, die mit einem anderen Stylesheet erst danach
            // kamen: seinen Text noch einmal lesen
            (
                "/**\n * Clean up a CSS content\n",
                "static void ns_fertig(struct content_css_data *c, void *pw)\n{\n}\n\n\
                 /* Erst `sammeln` für alle Stylesheets der Seite, dann ohne */\n\
                 void ns_css_nachholen(struct content *c, bool sammeln, unsigned selbst);\n\
                 bool ns_css_text_offen(const void *k); /* c/css_vorbereitung.c */\nbool ns_css_text_noetig(struct content *c);\n\
                 bool ns_css_text_noetig(struct content *c)\n{\n\treturn ns_css_text_offen(&((nscss_content *) c)->data);\n}\n\n\
                 void ns_css_nachholen(struct content *c, bool sammeln, unsigned selbst)\n{\n\
                 \tstruct content_css_data *d = &((nscss_content *) c)->data, neu;\n\
                 \tconst char *url;\n\tsize_t n = 0;\n\
                 \tconst char *s = (const char *) content__get_source_data(c, &n);\n\n\
                 \tif (s == NULL || n == 0)\n\t\treturn;\n\
                 \tif (sammeln) {\n\t\tns_css_dabei(d, s, n);\n\t\treturn;\n\t}\n\
                 \tif (content_count_users(c) > selbst || ns_programm_frei() < 1024 * 1024 + 4 * n || d->import_count > 0 || d->sheet == NULL ||\n\
                 \t    css_stylesheet_get_url(d->sheet, &url) != CSS_OK || !ns_css_nochmal(d))\n\t\treturn;\n\
                 \tif (nscss_create_css_data(&neu, url, d->charset, c->quirks, ns_fertig, NULL) == NSERROR_OK) {\n\
                 \t\tcss_error e = nscss_process_css_data(&neu, s, n);\n\
                 \t\tif ((e == CSS_OK || e == CSS_NEEDDATA) && nscss_convert_css_data(&neu) == CSS_OK && neu.import_count == 0) {\n\
                 \t\t\tcss_stylesheet *alt = d->sheet;\n\
                 \t\t\td->sheet = neu.sheet;\n\
                 \t\t\tneu.sheet = alt;\n\
                 \t\t}\n\
                 \t\tnscss_destroy_css_data(&neu);\n\
                 \t}\n\
                 \tns_css_nochmal(NULL);\n\
                 }\n\n\
                 /**\n * Clean up a CSS content\n",
            ),
            (
                "static void nscss_destroy_css_data(struct content_css_data *c)\n{\n\tuint32_t i;\n",
                "static void nscss_destroy_css_data(struct content_css_data *c)\n{\n\tuint32_t i;\n\n\tns_css_vergessen(c);\n",
            ),
        ],
    )
}

/// `content/handlers/html/css.c` als geprüfte Kopie: Ob ein Stylesheet nach
/// seinem `media` gilt, sagt c/css_vorbereitung.c – auch bei
/// `media="(prefers-color-scheme: dark)"`. Vor der Auswahl der Stile fragt es
/// c/design.c nach dunklen Farben des Browsers.
fn html_css_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/css.c",
        "html_css.c",
        &[
            (
                "\t\tNSLOG(netsurf, INFO, \"done stylesheet slot %d '%s'\", i,\n",
                "\t\t{\n\t\t\textern void ns_stil_texte_weg(html_content *c); /* c/spaet.c */\n\t\t\tns_stil_texte_weg(parent);\n\t\t}\n\
                 \t\tNSLOG(netsurf, INFO, \"done stylesheet slot %d '%s'\", i,\n",
            ),
            (
                // Ging beim Empfang der Speicher aus, ist es leer, und die Seite
                // stünde ohne Abstände und mit Titel und Skripten als Text da
                "\t\tif (sheet != NULL) {\n\t\t\t/* TODO: Pass the sheet's full media query, instead of\n",
                "\t\tif (i == STYLESHEET_BASE) {\n\t\t\tsize_t n = 0;\n\
                 \t\t\tif (sheet == NULL || css_stylesheet_size(sheet, &n) != CSS_OK || n < 8192) {\n\
                 \t\t\t\tcss_select_ctx_destroy(select_ctx);\n\t\t\t\treturn NSERROR_NOMEM;\n\t\t\t}\n\t\t}\n\n\
                 \t\tif (sheet != NULL) {\n\t\t\t/* TODO: Pass the sheet's full media query, instead of\n",
            ),
            ("#include \"html/css.h\"\n", "#include \"html/css.h\"\n\n/* ESP32-OS: c/css_vorbereitung.c, c/design.c */\nbool ns_medien_schirm(const char *media);\nvoid ns_design_farben(html_content *c);\n/* css_inhalt.c */\nvoid ns_css_nachholen(struct content *c, bool sammeln, unsigned selbst);\n\
                void ns_hlcache_leeren(void); /* hlcache.c */\nbool ns_llcache_da(const struct llcache_handle *h); /* llcache.c */\n\n\
                /* `rel=\"preload\" onload=\"this.rel='stylesheet'\"`, `media=\"print\"\n\
                 * onload=\"this.media='all'\"`: Es gilt, sobald es da ist. */\n\
                static bool gilt_spaeter(dom_node *node)\n{\n\tdom_string *s = NULL;\n\tbool ja;\n\
                \tif (dom_element_get_attribute(node, corestring_dom_onload, &s) != DOM_NO_ERR || s == NULL)\n\t\treturn false;\n\
                \tja = strstr(dom_string_data(s), \"stylesheet\") != NULL || strstr(dom_string_data(s), \"media\") != NULL;\n\
                \tdom_string_unref(s);\n\treturn ja;\n}\n"),
            // Reicht der Platz für den Text nicht (ein Stück, oft 300 KB), fehlte
            // die ganze Gestaltung: erst die Texte hergeben, die niemand braucht
            (
                "\texc = dom_node_get_text_content(node, &style);\n\tif ((exc != DOM_NO_ERR) || (style == NULL)) {\n\t\tNSLOG(netsurf, INFO, \"No text content\");\n",
                "\texc = dom_node_get_text_content(node, &style);\n\tif (exc == DOM_NO_MEM_ERR) {\n\t\textern void llcache_clean(bool purge);\n\t\tllcache_clean(true);\n\t\texc = dom_node_get_text_content(node, &style);\n\t}\n\tif ((exc != DOM_NO_ERR) || (style == NULL)) {\n\t\tNSLOG(netsurf, INFO, \"No text content\");\n",
            ),
            (
                "\t/* Create selection context */\n\tcss_ret = css_select_ctx_create(&select_ctx);\n",
                "\tfor (i = STYLESHEET_START; c->select_ctx == NULL && i < 2 * c->stylesheet_count; i++) {\n\
                 \t\tconst uint32_t k = i % c->stylesheet_count;\n\n\
                 \t\tif (k >= STYLESHEET_START && c->stylesheets[k].sheet != NULL && content_get_type(c->stylesheets[k].sheet) == CONTENT_CSS) {\n\
                 \t\t\tstruct content *b = hlcache_handle_get_content(c->stylesheets[k].sheet);\n\t\t\tunsigned j, selbst = 0; /* zweimal verlinkt: beide Nutzer sind von hier */\n\
                 \t\t\tfor (j = STYLESHEET_START; j < c->stylesheet_count; j++)\n\t\t\t\tselbst += c->stylesheets[j].sheet != NULL && hlcache_handle_get_content(c->stylesheets[j].sheet) == b;\n\
                 \t\t\tns_css_nachholen(b, i == k, selbst);\n\t\t}\n\
                 \t}\n\
                 \tns_design_farben(c);\n\n\t/* Create selection context */\n\tcss_ret = css_select_ctx_create(&select_ctx);\n",
            ),
            (
                "/**\n * process a stylesheet that has been modified.\n */\n",
                "unsigned ns_stil_gelesen; /* für Tests */\n\n\
                 /* ESP32-OS: Kommt der Text eines <style> noch an? Sonst las jedes Stück aus\n \
                 * dem Netz das ganze Stylesheet neu. Offen ist es, solange danach nichts kam. */\n\
                 static bool noch_offen(html_content *c, dom_node *style)\n{\n\
                 \tdom_node *n = dom_node_ref(style), *m;\n\tbool offen = !c->parse_completed && !ns_llcache_da(c->base.llcache);\n\n\
                 \twhile (offen && n != NULL) {\n\
                 \t\tm = NULL;\n\
                 \t\tif (dom_node_get_next_sibling(n, &m) == DOM_NO_ERR && m != NULL) {\n\
                 \t\t\tdom_node_unref(m);\n\t\t\toffen = false;\n\t\t\tbreak;\n\t\t}\n\
                 \t\tif (dom_node_get_parent_node(n, &m) != DOM_NO_ERR)\n\t\t\tm = NULL;\n\
                 \t\tdom_node_unref(n);\n\t\tn = m;\n\t}\n\
                 \tif (n != NULL)\n\t\tdom_node_unref(n);\n\treturn offen;\n}\n\n\
                 /**\n * process a stylesheet that has been modified.\n */\n",
            ),
            (
                "\tbool all_done = true;\n\n\tfor (i = 0, s = c->stylesheets; i != c->stylesheet_count; i++, s++) {\n\t\tif (c->stylesheets[i].modified) {\n\t\t\tall_done",
                "\tbool all_done = true, offen = false;\n\n\tfor (i = 0, s = c->stylesheets; i != c->stylesheet_count; i++, s++) {\n\t\tif (c->stylesheets[i].modified && noch_offen(c, s->node)) {\n\t\t\toffen = true;\n\t\t} else if (c->stylesheets[i].modified) {\n\t\t\tns_stil_gelesen++;\n\t\t\tall_done",
            ),
            (
                "\tif (all_done == false) {\n",
                "\tif (all_done && offen) {\n\t\tguit->misc->schedule(20, html_css_process_modified_styles, c);\n\t} else if (all_done == false) {\n",
            ),
            (
                "\t\tif (strcasestr(dom_string_data(val), \"screen\") == NULL &&\n\t\t\t\tstrcasestr(dom_string_data(val),\n\t\t\t\t\t\t\"all\") == NULL) {\n\t\t\tdom_string_unref(val);\n",
                "\t\tif (!ns_medien_schirm(dom_string_data(val))) {\n\t\t\tdom_string_unref(val);\n",
            ),
            (
                "\t\tif (strcasestr(dom_string_data(val), \"screen\") == NULL &&\n\t\t\t\tstrcasestr(dom_string_data(val),\n\t\t\t\t\t\t\"all\") == NULL) {\n\t\t\ts->unused = true;\n",
                "\t\tif (!ns_medien_schirm(dom_string_data(val))) {\n\t\t\ts->unused = true;\n",
            ),
            (
                "\t\tif (strcasestr(dom_string_data(media), \"screen\") == NULL &&\n\t\t    strcasestr(dom_string_data(media), \"all\") == NULL) {\n",
                "\t\tif (!ns_medien_schirm(dom_string_data(media)) && !gilt_spaeter(node)) {\n",
            ),
            (
                "\tif (strcasestr(dom_string_data(rel), \"stylesheet\") == NULL) {\n",
                "\tif (strcasestr(dom_string_data(rel), \"stylesheet\") == NULL && !gilt_spaeter(node)) {\n",
            ),
            // Ein grosses <style> kommt in vielen Stücken an, und NetSurf las es
            // nach jedem neu; jede Fassung blieb bis zu 20 s im Speicher (bei
            // watson.ch 220 KB Text, dreimal je 700 KB Regeln). Erst lesen, wenn
            // es zu Ende ist, und die alte Fassung gleich hergeben.
            (
                "\t\t\thlcache_handle_release(s->sheet);\n\t\t}\n\t\ts->sheet = sheet;\n",
                "\t\t\thlcache_handle_release(s->sheet);\n\t\t\tns_hlcache_leeren();\n\t\t}\n\t\ts->sheet = sheet;\n",
            ),
            (
                "/* exported function documented in html/css.h */\nbool html_css_update_style(html_content *c, dom_node *style)\n{\n",
                "/* Folgt auf `n` oder, was es enthält, schon etwas? Dann ist es zu Ende. */\n\
                 static bool ns_zu_ende(dom_node *n)\n{\n\
                 \tdom_node *k = NULL, *e = NULL;\n\
                 \tif (dom_node_get_next_sibling(n, &k) == DOM_NO_ERR && k == NULL &&\n\
                 \t    dom_node_get_parent_node(n, &e) == DOM_NO_ERR && e != NULL) {\n\
                 \t\tdom_node_get_next_sibling(e, &k);\n\t\tdom_node_unref(e);\n\t}\n\
                 \tif (k != NULL)\n\t\tdom_node_unref(k);\n\
                 \treturn k != NULL;\n}\n\n\
                 static void ns_stile_pruefen(void *pw)\n{\n\
                 \thtml_content *c = pw;\n\tbool offen = false;\n\tunsigned i;\n\
                 \tfor (i = 0; !ns_llcache_da(c->base.llcache) && i != c->stylesheet_count; i++)\n\
                 \t\toffen |= c->stylesheets[i].modified && !ns_zu_ende(c->stylesheets[i].node);\n\
                 \t/* (stockt die Leitung, gilt vorerst, was da ist) */\n\
                 \tguit->misc->schedule(offen ? 400 : 0, html_css_process_modified_styles, c);\n}\n\n\
                 /* exported function documented in html/css.h */\nbool html_css_update_style(html_content *c, dom_node *style)\n{\n",
            ),
            (
                "\ts->modified = true;\n\n\tguit->misc->schedule(0, html_css_process_modified_styles, c);\n",
                "\ts->modified = true;\n\n\tguit->misc->schedule(0, ns_stile_pruefen, c);\n",
            ),
            (
                "\tguit->misc->schedule(-1, html_css_process_modified_styles, html);\n",
                "\tguit->misc->schedule(-1, html_css_process_modified_styles, html);\n\tguit->misc->schedule(-1, ns_stile_pruefen, html);\n",
            ),
        ],
    )
}

/// `desktop/browser_window.c` als geprüfte Kopie (Q3): eine neue Seite im
/// Hauptfenster (nicht in einem Rahmen) leert die Tabelle der eigenen
/// CSS-Eigenschaften (c/css_vorbereitung.c) – sonst färbten die Variablen
/// der vorigen Seite die nächste (Board 26.11.: nach der DuckDuckGo-App
/// fehlte auf html.duckduckgo das Logo).
fn browser_window_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "desktop/browser_window.c",
        "browser_window.c",
        &[
        // Adresse der Seite, wie sie ihr Skript zuletzt setzte (pushState): zum
        // Anzeigen, für Sprungmarken und „Neu laden“ (c/js_quickjs.c)
        ("#include \"desktop/browser_history.h\"\n", "#include \"desktop/browser_history.h\"\n\nnsurl *ns_js_adresse(const struct browser_window *bw);\n"),
        (
            "\t} else if (bw->frag_id == NULL) {\n\t\tif (bw->internal_nav) {\n\t\t\turl = bw->loading_parameters.url;\n\t\t} else {\n\t\t\turl = hlcache_handle_get_url(bw->current_content);\n",
            "\t} else if (bw->frag_id == NULL) {\n\t\tif (bw->internal_nav) {\n\t\t\turl = bw->loading_parameters.url;\n\t\t} else {\n\t\t\turl = ns_js_adresse(bw);\n",
        ),
        (
            "\t\t/* Combine URL and Fragment */\n\t\tif (bw->internal_nav) {\n\t\t\turl = bw->loading_parameters.url;\n\t\t} else {\n\t\t\turl = hlcache_handle_get_url(bw->current_content);\n",
            "\t\t/* Combine URL and Fragment */\n\t\tif (bw->internal_nav) {\n\t\t\turl = bw->loading_parameters.url;\n\t\t} else {\n\t\t\turl = ns_js_adresse(bw);\n",
        ),
        ("\t\t\t\turl,\n\t\t\t\thlcache_handle_get_url(bw->current_content),\n", "\t\t\t\turl,\n\t\t\t\tns_js_adresse(bw),\n"),
        // (auch mit `?`: Dieselbe Adresse mit Sprungmarke lädt nichts neu)
        ("\t\t    (fetch_is_post == false) &&\n\t\t    (nsurl_has_component(url, NSURL_QUERY) == false)) {\n", "\t\t    (fetch_is_post == false)) {\n"),
        ("\tif (bw->current_content != NULL) {\n\t\treturn hlcache_handle_get_url(bw->current_content);\n", "\tif (bw->current_content != NULL) {\n\t\treturn ns_js_adresse(bw);\n"),
        ("\treload_url = hlcache_handle_get_url(bw->current_content);\n", "\treload_url = ns_js_adresse(bw);\n"),
        (
            "\tNSLOG(netsurf, INFO, \"bw %p, url %s\", bw, nsurl_access(url));\n",
            "\tNSLOG(netsurf, INFO, \"bw %p, url %s\", bw, nsurl_access(url));\n\n\t/* ESP32-OS: Knöpfe der eigenen Seiten (c/lesezeichen.c) */\n\t{\n\t\textern bool ns_eigene_adresse(struct browser_window *bw, struct nsurl *url);\n\t\tif (ns_eigene_adresse(bw, url))\n\t\t\treturn NSERROR_OK;\n\t}\n\n\t/* ESP32-OS Q3: neue Seite im Hauptfenster: CSS-Variablen leeren */\n\tif (bw->parent == NULL) {\n\t\textern void ns_css_variablen_leeren(void);\n\t\textern void ns_design_seite(struct browser_window *bw);\n\t\tns_css_variablen_leeren();\n\t\tns_design_seite(bw);\n\t}\n",
        ),
        (
            // Q2.4: Fehler beim Laden in der Meldungsleiste (c/meldung.c)
            "\t/* Unexpected OK? */\n\tassert(code != NSERROR_OK);\n",
            "\t/* Unexpected OK? */\n\tassert(code != NSERROR_OK);\n\n\
             \t/* ESP32-OS (Y2): Speicherfehler einer Seite mit JavaScript – ohne\n\
             \t * JavaScript neu laden statt Fehlerseite (c/ohne_js.c) */\n\
             \textern bool ns_ohne_js_bei_fehler(struct browser_window *bw, hlcache_handle *c, nserror code);\n\
             \tbool ns_ohne_js_neu = ns_ohne_js_bei_fehler(bw, c, code);\n\n\
             \t/* ESP32-OS (Q2.4): Meldungsleiste (c/meldung.c) */\n\
             \tif (!ns_ohne_js_neu) {\n\
             \t\textern void ns_meldung_fehler(struct browser_window *bw, nserror code, const char *grund);\n\
             \t\tns_meldung_fehler(bw, code, event->data.errordata.errormsg);\n\
             \t}\n",
        ),
        (
            "\thlcache_handle_release(c);\n\n\tswitch (code) {\n",
            "\thlcache_handle_release(c);\n\n\
             \t/* ESP32-OS (Y2): Neuladen ohne JavaScript ist geplant */\n\
             \tif (ns_ohne_js_neu)\n\
             \t\treturn NSERROR_OK;\n\n\
             \tswitch (code) {\n",
        ),
        (
            // Extremtest 6.12. (Board, zwei Abstürze nach „HTML abgeschnitten“
            // und NSERROR_DOM): die Adresse gehört dem Inhalt, der gleich
            // freigegeben wird – danach lasen nsurl_ref/nsurl_access
            // freigegebenen Speicher. Eigene Referenz bis zum Ende.
            "\tnserror res;\n\tnsurl *url = hlcache_handle_get_url(c);\n",
            "\tnserror res;\n\t/* ESP32-OS: eigene Referenz, der Inhalt wird unten freigegeben */\n\tnsurl *url = nsurl_ref(hlcache_handle_get_url(c));\n",
        ),
        (
            // Scheitert die Fehlerseite selbst (Speicher), nicht wieder die
            // Fehlerseite laden: am Board 109-mal hintereinander, bis zum
            // Absturz. Die Meldungsleiste zeigt den Fehler trotzdem.
            "\t\tres = browser_window__handle_fetcherror(bw, message, url);\n\t\tbreak;\n\t}\n\n\treturn res;\n}\n",
            "\t\t/* ESP32-OS: keine Fehlerseite für die Fehlerseite (Schleife) */\n\t\tif (nsurl_compare(url, corestring_nsurl_about_query_fetcherror, NSURL_COMPLETE))\n\t\t\tres = NSERROR_OK;\n\t\telse {\n\t\t\textern void ns_wlan_abwarten(struct browser_window *, nsurl *); /* c/ohne_js.c */\n\t\t\tns_wlan_abwarten(bw, url); /* (danach gelten die Angaben der Fehlerseite) */\n\t\t\tres = browser_window__handle_fetcherror(bw, message, url);\n\t\t}\n\t\tbreak;\n\t}\n\n\tnsurl_unref(url);\n\treturn res;\n}\n",
        ),
        (
            // Extremtest 12.12. (Board, Browser-Absturz strcmp(NULL) in
            // fbtk_set_text nach grosser, gekürzter Seite): bei knappem
            // Speicher liefert strdup NULL, und NULL ging als Statustext an
            // die Oberfläche. Dann den Status einfach nicht setzen.
            "\t\tfree(bw->status.text);\n\t\tbw->status.text = strdup(text);\n\t\tbw->status.text_len = text_len;\n",
            "\t\tfree(bw->status.text);\n\t\tbw->status.text = strdup(text);\n\t\tbw->status.text_len = text_len;\n\t\t/* ESP32-OS: kein Speicher für den Text – Status auslassen */\n\t\tif (bw->status.text == NULL) {\n\t\t\tbw->status.text_len = 0;\n\t\t\treturn;\n\t\t}\n",
        ),
        // mailto:, tel: … ohne Meldung sähe es aus, als ginge der Tipp daneben
        ("\t\tres = guit->misc->launch_url(params->url);\n", "\t\tres = guit->misc->launch_url(params->url);\n\t\tif (bw->window != NULL) {\n\t\t\textern void ns_meldung_fremder_verweis(struct gui_window *gw); /* c/meldung.c */\n\t\t\tns_meldung_fremder_verweis(bw->window);\n\t\t}\n"),
        // Eine Fehlerseite steht nicht im Verlauf: Sie bekam die Rollstellung
        // der Seite davor, und ihre Überschrift war weg
        ("\tif (browser_window_history_get_scroll(bw, &sx, &sy) == NSERROR_OK) {\n", "\tif (!bw->internal_nav && browser_window_history_get_scroll(bw, &sx, &sy) == NSERROR_OK) {\n"),
        (
            // Im dunklen Design blitzte der Browser beim Öffnen weiss auf
            "\t\treturn (ctx->plot->rectangle(ctx, plot_style_fill_white, clip) == NSERROR_OK);\n",
            "\t\t/* ESP32-OS: noch keine Seite: Grund der Startseite (c/lesezeichen.c) */\n\t\textern bool ns_dunkel(void);\n\t\tconst plot_style_t leer = { .fill_type = PLOT_OP_TYPE_SOLID, .fill_colour = ns_dunkel() ? 0x2a1a12 : 0xfbf6f3 };\n\t\treturn (ctx->plot->rectangle(ctx, &leer, clip) == NSERROR_OK);\n",
        )],
    )
}

/// `content/handlers/css/select.c` als geprüfte Kopie (Q3): style-Attribute
/// gehen durch c/css_vorbereitung.c wie die Stylesheets.
fn css_hints_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/css/hints.c",
        "css_hints.c",
        &[
            ("#include \"css/hints.h\"\n", "#include \"css/hints.h\"\n\n/* ESP32-OS: c/svg.c */\nbool ns_ist_svg(struct dom_node *n);\n"),
            // Symbole sind oft `1em` gross
            (
                "\tif (len > read && data[read] == '%')\n\t\t*unit = CSS_UNIT_PCT;\n\telse\n\t\t*unit = CSS_UNIT_PX;\n\n\treturn true;\n",
                "\tif (len > read && data[read] == '%')\n\t\t*unit = CSS_UNIT_PCT;\n\telse if (len > read && data[read] == 'e')\n\t\t*unit = CSS_UNIT_EM;\n\telse\n\t\t*unit = CSS_UNIT_PX;\n\n\treturn true;\n",
            ),
            (
                "\t\tcss_hint_list(pw, node);\n\t\tbreak;\n\tdefault:\n",
                "\t\tcss_hint_list(pw, node);\n\t\tbreak;\n\tcase DOM_HTML_ELEMENT_TYPE__UNKNOWN:\n\t\tif (ns_ist_svg(node)) {\n\t\t\tcss_hint_height(pw, node);\n\t\t\tcss_hint_width(pw, node);\n\t\t}\n\t\tbreak;\n\tdefault:\n",
            ),
            // Ohne Farben am `<body>` ist gleich, ob der Verweis besucht ist
            (
                "\terror = node_is_visited(ctx, node, &is_visited);\n",
                "\tis_visited = false;\n\tdom_element_has_attribute(bodynode, corestring_dom_vlink, &is_visited);\n\tif (!is_visited)\n\t\tdom_element_has_attribute(bodynode, corestring_dom_link, &is_visited);\n\tif (!is_visited)\n\t\treturn;\n\n\terror = node_is_visited(ctx, node, &is_visited);\n",
            ),
        ],
    )
}

fn css_select_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let datei = kopie_mit(
        q,
        ziel,
        "content/handlers/css/select.c",
        "css_select.c",
        &[
            (
                "\terror = css_stylesheet_append_data(sheet, data, len);\n",
                "\t{\n\t\t/* ESP32-OS Q3: var(), calc() … im style-Attribut */\n\t\tsize_t vn = 0;\n\t\tchar *v = ns_css_inline((const char *) data, len, &vn);\n\t\tif (v == NULL)\n\t\t\terror = css_stylesheet_append_data(sheet, data, len);\n\t\telse\n\t\t\terror = vn > 0 ? css_stylesheet_append_data(sheet, (const uint8_t *) v, vn) : CSS_OK;\n\t\tfree(v);\n\t}\n",
            ),
            (
                "#include \"css/select.h\"\n",
                "#include \"css/select.h\"\n\n/* ESP32-OS Q3: c/css_vorbereitung.c */\n#include <stdlib.h>\nchar *ns_css_inline(const char *s, size_t n, size_t *aus_n);\n\
                 /* c/erzeugt.c */\nbool ns_gewaehlt(dom_node *n);\nbool ns_stil_allein;\n",
            ),
            (
                "\t/** \\todo Support checked nodes */\n\n\t*match = false;\n",
                "\t*match = ns_gewaehlt(node);\n",
            ),
            (
                "\tfor (pseudo_element = CSS_PSEUDO_ELEMENT_NONE + 1;\n",
                "\t/* ESP32-OS: Teile eines <svg> (c/svg.c) haben keinen Vorfahren, an dem sich\n\t * `*::after` ausrechnen liesse */\n\tif (ns_stil_allein)\n\t\treturn styles;\n\n\tfor (pseudo_element = CSS_PSEUDO_ELEMENT_NONE + 1;\n",
            ),
            // Erneute Wahl am selben Knoten: Die alten Daten blieben liegen
            (
                "\tassert(old_node_data == NULL);\n",
                "\tif (old_node_data != NULL && libcss_node_data != NULL)\n\t\tcss_libcss_node_data_handler(&selection_handler, CSS_NODE_DELETED, NULL, n, NULL, old_node_data);\n",
            ),
            (
                "\tint32_t cnt = 0;\n",
                "\tint32_t cnt = 0;\n\t/* ESP32-OS: nur, ob es welche gibt (css_select_select.c) */\n\tconst bool eins = *count < 0;\n",
            ),
            (
                "\t\t\tcnt += node_count_siblings_check(node, same_name, node_name);\n\t\t} while (node != NULL);\n",
                "\t\t\tcnt += node_count_siblings_check(node, same_name, node_name);\n\t\t} while (node != NULL && (cnt == 0 || !eins));\n\t\tdom_node_unref(node);\n",
            ),
            (
                "\t\t\tcnt += node_count_siblings_check(node, same_name, node_name);\n\n\t\t} while (node != NULL);\n",
                "\t\t\tcnt += node_count_siblings_check(node, same_name, node_name);\n\t\t} while (node != NULL && (cnt == 0 || !eins));\n\t\tdom_node_unref(node);\n",
            ),
            (
                "\t\t\twhile (start <= last_start) {\n\t\t\t\tif (strncasecmp(",
                "\t\t\twhile (start <= last_start) {\n\t\t\t\tif (((*start ^ *vdata) & ~32) == 0 &&\n\t\t\t\t    strncasecmp(",
            ),
        ],
    );
    lokale_aenderungen(&datei, "css_fix.local.txt");
    datei
}

/// `content/handlers/html/script.c` als geprüfte Kopie (Q3): NetSurf
/// führte `<script type="module">` als klassisches Skript aus – am Board 40
/// der 61 JS-Fehler der 30 Testseiten („Unexpected token '{'“ bei `import`,
/// „unsupported keyword: export“). Ein Browser ohne ES-Module überspringt
/// solche Skripte (und Import-Maps) und führt `nomodule`-Skripte aus, wie es
/// NetSurf ohnehin tut.
fn script_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/script.c",
        "html_script.c",
        &[(
            "\tNSLOG(netsurf, INFO, \"script %i '%s'\", c->scripts_count,\n",
            "\t/* ESP32-OS: Werbung, Zählung und Zustimmung dazu (c/ohne_js.c) */\n\
             \tif (ns_fremdskript(joined)) {\n\
             \t\tnsurl_unref(joined);\n\
             \t\treturn DOM_HUBBUB_OK;\n\
             \t}\n\n\
             \tNSLOG(netsurf, INFO, \"script %i '%s'\", c->scripts_count,\n",
        ),
        (
            "typedef bool (script_handler_t)(struct jsthread *jsthread, const uint8_t *data, size_t size, const char *name);\n",
            "typedef bool (script_handler_t)(struct jsthread *jsthread, const uint8_t *data, size_t size, const char *name);\n\
             bool ns_fremdskript(struct nsurl *url);\n",
        ),
        (
            "	exc = dom_element_get_attribute(node, corestring_dom_type, &mimetype);
	if (exc != DOM_NO_ERR || mimetype == NULL) {
		mimetype = dom_string_ref(corestring_dom_text_javascript);
	}
",
            "	exc = dom_element_get_attribute(node, corestring_dom_type, &mimetype);
	if (exc != DOM_NO_ERR || mimetype == NULL) {
		mimetype = dom_string_ref(corestring_dom_text_javascript);
	}

\
             	/* ESP32-OS Q3: ES-Module und Import-Maps nicht ausführen */
\
             	if ((dom_string_byte_length(mimetype) == 6 &&
\
             	     strncasecmp(dom_string_data(mimetype), \"module\", 6) == 0) ||
\
             	    (dom_string_byte_length(mimetype) == 9 &&
\
             	     strncasecmp(dom_string_data(mimetype), \"importmap\", 9) == 0)) {
\
             		NSLOG(jserrors, WARNING, \"Modul-Skript übersprungen\");
\
             		dom_string_unref(mimetype);
\
             		return DOM_HUBBUB_OK;
\
             	}
",
        ),
        (
            "\t\t\tif (html->scripts[i].data.handle != NULL) {\n\
             \t\t\t\thlcache_handle_release(html->scripts[i].data.handle);\n",
            "\t\t\tif (html->scripts[i].data.handle != NULL) {\n\
             \t\t\t\t/* ESP32-OS (Y1): ein noch ladendes Skript einer\n\
             \t\t\t\t * verworfenen Seite nicht zu Ende laden (sonst\n\
             \t\t\t\t * kämen z. B. bei 20min.ch 2,5 MB Skripte an,\n\
             \t\t\t\t * während schon die nächste Seite lädt) */\n\
             \t\t\t\tif (content_get_status(html->scripts[i].data.handle) == CONTENT_STATUS_LOADING)\n\
             \t\t\t\t\thlcache_handle_abort(html->scripts[i].data.handle);\n\
             \t\t\t\thlcache_handle_release(html->scripts[i].data.handle);\n",
        )],
    )
}

/// `content/hlcache.c` als geprüfte Kopie (Y1): Eine HTML-Seite, die
/// niemand mehr nutzt (Stopp, „ohne JS neu laden“, neue Adresse), blieb im
/// Cache, solange sie noch lud – mit DOM und allen Skript-Abrufen. Am Board
/// lud so bei 20min.ch die verworfene Seite 2,5 MB Skripte weiter, während
/// die neue schon lud: Speicherfehler. Solche Seiten werden jetzt wie beim
/// Beenden abgebrochen und freigegeben (ihre laufenden Skript-Abrufe bricht
/// die Kopie von script.c ab).
fn hlcache_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/hlcache.c",
        "hlcache.c",
        &[(
            "\t\tif (content__get_status(entry->content) == CONTENT_STATUS_LOADING) {\n\
             \t\t\tif (force_clean == false)\n\
             \t\t\t\tcontinue;\n",
            "\t\tif (content__get_status(entry->content) == CONTENT_STATUS_LOADING) {\n\
             \t\t\t/* ESP32-OS (Y1): verlassene HTML-Seiten nicht zu Ende laden */\n\
             \t\t\tif (force_clean == false &&\n\
             \t\t\t    entry->content->handler->type() != CONTENT_HTML)\n\
             \t\t\t\tcontinue;\n\
             \t\t\tif (force_clean == false)\n\
             \t\t\t\tns_hlcache_verlassen++;\n",
        ),
        (
            "\t\tcontent_remove_user(handle->entry->content,\n\
             \t\t\t\thlcache_content_callback, handle);\n",
            "\t\tcontent_remove_user(handle->entry->content,\n\
             \t\t\t\thlcache_content_callback, handle);\n\
             \t\t/* ESP32-OS (Y1): verlassene, noch ladende HTML-Seite gleich\n\
             \t\t * aufräumen, nicht erst beim nächsten Durchgang (20 s) */\n\
             \t\tif (content_count_users(handle->entry->content) == 0 &&\n\
             \t\t    content__get_status(handle->entry->content) == CONTENT_STATUS_LOADING &&\n\
             \t\t    handle->entry->content->handler->type() == CONTENT_HTML)\n\
             \t\t\tguit->misc->schedule(0, hlcache_clean, NULL);\n",
        ),
        (
            "#include \"content/content_factory.h\"\n",
            "#include \"content/content_factory.h\"\n\n\
             /* ESP32-OS (Y1): freigegebene verlassene Seiten (Messprotokoll, Test) */\n\
             unsigned ns_hlcache_verlassen;\n\n\
             /* neuer Inhalt, für dessen Benutzer der Speicher fehlte */\n\
             static struct hlcache_entry *ns_halb;\n",
        ),
        (
            "/**\n * Determine if the specified MIME type is acceptable\n",
            "/* ESP32-OS: jetzt aufräumen (ns_alte_seite_weg in c/tabs.c) */\n\
             void ns_hlcache_leeren(void)\n{\n\thlcache_clean(NULL);\n}\n\n\
             /**\n * Determine if the specified MIME type is acceptable\n",
        ),
        // Bilder, Skripte und Stylesheets einer Seite stehen in der Liste vor ihr
        // und werden erst frei, wenn sie weg ist: noch einmal durchgehen. Sonst
        // blieben nach einem Seitenwechsel mehrere MB verstreut liegen.
        (
            "\tfor (entry = hlcache->content_list; entry != NULL; entry = next) {\n\t\tnext = entry->next;\n\n\t\tif (entry->content == NULL)\n\t\t\tcontinue;\n\n\t\tif (content_count_users(entry->content) != 0)\n",
            "\tfor (bool weg = true; weg; ) {\n\tweg = false;\n\tfor (entry = hlcache->content_list; entry != NULL; entry = next) {\n\t\tnext = entry->next;\n\n\t\tif (entry->content == NULL)\n\t\t\tcontinue;\n\n\t\tif (content_count_users(entry->content) != 0)\n",
        ),
        (
            "\t\t/* Destroy entry */\n\t\tfree(entry);\n\t}\n\n\t/* Attempt to clean the llcache */\n",
            "\t\t/* Destroy entry */\n\t\tfree(entry);\n\t\tweg = true;\n\t}\n\t}\n\n\t/* Attempt to clean the llcache */\n",
        ),
        // Voller Speicher: ganz eintragen oder gar nicht
        (
            "\t\t/* Insert into cache */\n\t\tentry->prev = NULL;\n",
            "\t\t/* ESP32-OS: erst den Benutzer eintragen, sonst bliebe bei vollem\n\t\t * Speicher ein Eintrag ohne Benutzer und ohne Abruf zurück\n\t\t * (hlcache_migrate_ctx räumt ihn auf) */\n\t\tif (content_add_user(entry->content,\n\t\t\t\thlcache_content_callback, ctx->handle) == false) {\n\t\t\tns_halb = entry;\n\t\t\treturn NSERROR_NOMEM;\n\t\t}\n\n\t\t/* Insert into cache */\n\t\tentry->prev = NULL;\n",
        ),
        (
            "\t\t/* Found a suitable content: no longer need low-level handle */\n\t\tllcache_handle_release(ctx->llcache);\n\t\thlcache->hit_count++;\n\t}\n\n\t/* Associate handle with content */\n\tif (content_add_user(entry->content,\n\t\t\thlcache_content_callback, ctx->handle) == false)\n\t\treturn NSERROR_NOMEM;\n",
            "\t\t/* Associate handle with content */\n\t\tif (content_add_user(entry->content,\n\t\t\t\thlcache_content_callback, ctx->handle) == false)\n\t\t\treturn NSERROR_NOMEM;\n\n\t\t/* Found a suitable content: no longer need low-level handle */\n\t\tllcache_handle_release(ctx->llcache);\n\t\thlcache->hit_count++;\n\t}\n",
        ),
        (
            "\t\t\t\t\t\tctx->handle->pw);\n\t\t\t}\n\n\t\t\tllcache_handle_abort(ctx->llcache);\n\t\t\tllcache_handle_release(ctx->llcache);\n\t\t}\n\t} else if (type == CONTENT_NONE &&\n",
            "\t\t\t\t\t\tctx->handle->pw);\n\t\t\t}\n\n\t\t\tllcache_handle_abort(ctx->llcache);\n\t\t\tif (halb != NULL) {\n\t\t\t\tcontent_destroy(halb->content);\n\t\t\t\tfree(halb);\n\t\t\t} else {\n\t\t\t\tllcache_handle_release(ctx->llcache);\n\t\t\t}\n\t\t}\n\t} else if (type == CONTENT_NONE &&\n",
        ),
        (
            "\t\terror = hlcache_find_content(ctx, effective_type);\n",
            "\t\terror = hlcache_find_content(ctx, effective_type);\n\t\thlcache_entry *halb = ns_halb;\n\t\tns_halb = NULL;\n",
        ),
        ],
    )
}

/// `frontends/framebuffer/schedule.c` als geprüfte Kopie (BR2): Bei vollem
/// Heap lieferte calloc NULL und `gettimeofday(&nscb->tv, …)` schrieb an
/// Adresse 8 (am Board: Absturz in `_gettimeofday_r`). Jetzt NSERROR_NOMEM.
fn schedule_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/schedule.c",
        "fb_schedule.c",
        &[
            (
                "\tnscb = calloc(1, sizeof(struct nscallback));\n\n\tgettimeofday(&nscb->tv, NULL);",
                "\tnscb = ns_frist_neu();\n\tif (nscb == NULL) {\n\t\treturn NSERROR_NOMEM; /* ESP32-OS (BR2) */\n\t}\n\n\tns_jetzt(&nscb->tv);",
            ),
            (
                "\tnexttime = cur_nscb->tv;\n\n\tgettimeofday(&tv, NULL);\n",
                "\tnexttime = cur_nscb->tv;\n\n\tns_jetzt(&tv);\n",
            ),
            (
                "        struct nscallback *cur_nscb;\n\n\tgettimeofday(&tv, NULL);\n\n        NSLOG",
                "        struct nscallback *cur_nscb;\n\n\tns_jetzt(&tv);\n\n        NSLOG",
            ),
            (
                "#include \"framebuffer/schedule.h\"\n",
                "#include \"framebuffer/schedule.h\"\n\n/* ESP32-OS: Fristen nach der Zeit seit dem Start. Die Uhr stellt sich nach dem\n * Verbinden von selbst, dann war auf einmal alles fällig oder lange nichts. */\nstatic void ns_jetzt(struct timeval *tv)\n{\n#ifdef ESP_PLATFORM\n\tstruct timespec t;\n\tclock_gettime(CLOCK_MONOTONIC, &t);\n\ttv->tv_sec = t.tv_sec;\n\ttv->tv_usec = t.tv_nsec / 1000;\n#else\n\tgettimeofday(tv, NULL);\n#endif\n}\n",
            ),
        // Fristen aus einem festen Vorrat: Fehlt sonst bei vollem Speicher eine
        // einzige, wartet der Browser für immer (Laden, Zeichnen)
        (
            "                        free (unlnk_nscb);\n",
            "                        ns_frist_frei(unlnk_nscb);\n",
        ),
        (
            "                        free(unlnk_nscb);\n",
            "                        ns_frist_frei(unlnk_nscb);\n",
        ),
        (
            "\tstruct timeval tv;\n\tvoid (*callback)(void *p);\n\tvoid *p;\n};\n",
            "\tstruct timeval tv;\n\tvoid (*callback)(void *p);\n\tvoid *p;\n};\n\n/* ESP32-OS: Vorrat an Fristen, beim ersten Mal geholt; erst darüber hinaus\n * einzeln. Frei ist, wer keine Funktion hat. */\n#define NS_FRISTEN 48\nstatic struct nscallback *ns_fristen;\n\nstatic struct nscallback *ns_frist_neu(void)\n{\n\tif (ns_fristen == NULL)\n\t\tns_fristen = calloc(NS_FRISTEN, sizeof *ns_fristen);\n\tfor (int i = 0; ns_fristen != NULL && i < NS_FRISTEN; i++)\n\t\tif (ns_fristen[i].callback == NULL)\n\t\t\treturn &ns_fristen[i];\n\treturn calloc(1, sizeof(struct nscallback));\n}\n\nstatic void ns_frist_frei(struct nscallback *f)\n{\n\tif (ns_fristen != NULL && f >= ns_fristen && f < ns_fristen + NS_FRISTEN)\n\t\tf->callback = NULL;\n\telse\n\t\tfree(f);\n}\n",
        ),
        ],
    )
}

/// `desktop/browser_history.c` als geprüfte Kopie: ohne Vorschaubilder. NetSurf
/// zeichnete dafür jede Seite zweimal zusätzlich, in Seitenbreite in einen
/// eigenen Puffer von 1,4 bis 3,6 MB; zu sehen sind sie hier nirgends.
fn verlauf_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "desktop/browser_history.c",
        "browser_history.c",
        &[
            (
                "\tchar *title;\n\tnserror ret;\n\n\tassert(bw);\n",
                "\tchar *title;\n\n\tassert(bw);\n",
            ),
            (
                "\t/* create thumbnail for localhistory view */\n\tNSLOG(netsurf, DEBUG,\n\t      \"Creating thumbnail for %s\", nsurl_access(entry->page.url));\n\n\tentry->page.bitmap = guit->bitmap->create(\n\t\t\tLOCAL_HISTORY_WIDTH, LOCAL_HISTORY_HEIGHT,\n\t\t\tBITMAP_CLEAR | BITMAP_OPAQUE);\n\tif (entry->page.bitmap != NULL) {\n\t\tret = guit->bitmap->render(entry->page.bitmap, content);\n\t\tif (ret != NSERROR_OK) {\n\t\t\t/* Thumbnail render failed */\n\t\t\tNSLOG(netsurf, WARNING, \"Thumbnail render failed\");\n\t\t}\n\t}\n",
                "\tentry->page.bitmap = NULL;\n",
            ),
        ],
    )
}

/// `desktop/hotlist.c` als geprüfte Kopie: Die Lesezeichen ersetzt die neue
/// Datei erst, wenn sie ganz dasteht (c/lesezeichen.c). NetSurf prüft das
/// Schreiben nicht; bei vollem Speicher waren sie beim Schliessen weg.
fn lesezeichen_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "desktop/hotlist.c",
        "hotlist.c",
        &[
            (
                "\tconst char *extension = \"-bk\";\n",
                "\tconst char *extension = \".neu\"; /* wie neu_pfad() */\n",
            ),
            (
                "/* Save the hotlist to to a file at the given path\n",
                "bool ns_datei_ersetzen(const char *ziel); /* c/lesezeichen.c */\n\
                 static bool ungesichert;\n\n/* Save the hotlist to to a file at the given path\n",
            ),
            // Beim Schliessen nur, wenn sich etwas geändert hat (Waveshare
            // 28.12.: Das hielt den Browser jedes Mal 1,5 bis 2 s auf)
            (
                "\tif (hl_ctx.save_scheduled == false && hl_ctx.save_path != NULL) {\n",
                "\tungesichert = true;\n\tif (hl_ctx.save_scheduled == false && hl_ctx.save_path != NULL) {\n",
            ),
            (
                "\terr = hotlist_save(hl_ctx.save_path);\n",
                "\terr = ungesichert ? hotlist_save(hl_ctx.save_path) : NSERROR_OK;\n",
            ),
            (
                "\t\tgoto cleanup;\n\t}\n\ncleanup:\n\tfree(temp_path);\n\n\treturn res;\n}\n\n\n/**\n * Scheduler",
                "\t\tgoto cleanup;\n\t}\n\tungesichert = false;\n\ncleanup:\n\tfree(temp_path);\n\n\treturn res;\n}\n\n\n/**\n * Scheduler",
            ),
            (
                "\t/* Remove old hotlist to handle non-POSIX rename() implementations. */\n\t(void)remove(path);\n\n\t/* Replace any old hotlist file with the one we just saved */\n\tif (rename(temp_path, path) != 0) {\n",
                "\tif (!ns_datei_ersetzen(path)) {\n",
            ),
            (
                "\t\t\t&tw, TREE_NODE_ENTRY | TREE_NODE_FOLDER);\n\tif (err != NSERROR_OK)\n\t\treturn err;\n\n\tfputs(",
                "\t\t\t&tw, TREE_NODE_ENTRY | TREE_NODE_FOLDER);\n\tif (err != NSERROR_OK) {\n\t\tfclose(fp);\n\t\treturn err;\n\t}\n\n\tfputs(",
            ),
        ],
    )
}

/// `frontends/framebuffer/fbtk/event.c` als geprüfte Kopie (B8): Tastencodes
/// ab 0x10000 sind schon Unicode (Zeichen der Bildschirmtastatur, auch
/// Grossbuchstaben, Umlaute, „%“ und „{|}~“, für die nsfb keine Codes hat;
/// c/flaeche_esp32os.c).
fn event_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/fbtk/event.c",
        "fbtk_event.c",
        &[(
            "fbtk_keycode_to_ucs4(int code, fbtk_modifier_type mods)\n{\n\tint ucs4 = -1;\n",
            "fbtk_keycode_to_ucs4(int code, fbtk_modifier_type mods)\n{\n\tint ucs4 = -1;\n\n\
             \t/* ESP32-OS (B8): schon Unicode (Bildschirmtastatur) */\n\
             \tif (code >= 0x10000)\n\t\treturn code - 0x10000;\n",
        )],
    )
}

/// `frontends/framebuffer/fbtk/bitmap.c` als geprüfte Kopie (Z27): Die
/// Werkzeugleiste ist 40 statt 30 px hoch (Vorschlag 15: grössere
/// Tippflächen). Ein Bild wurde auf die ganze Knopffläche gestreckt – jetzt
/// steht es in Originalgrösse mittig darin (Fläche gleich gross wie das Bild:
/// unverändert, z. B. Rollbalkenpfeile).
fn fbtk_bild_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/fbtk/bitmap.c",
        "fbtk_bitmap.c",
        &[(
            "\t/* plot the image */\n\tnsfb_plot_bitmap(nsfb,\n\t\t\t &rect,\n",
            "\t/* ESP32-OS (Z27): Bild in Originalgrösse mittig, nicht gestreckt */\n\
             \t{\n\
             \t\tint bw = widget->u.bitmap.bitmap->width;\n\
             \t\tint bh = widget->u.bitmap.bitmap->height;\n\
             \t\tif (rect.x1 - rect.x0 > bw) {\n\
             \t\t\trect.x0 += (rect.x1 - rect.x0 - bw) / 2;\n\
             \t\t\trect.x1 = rect.x0 + bw;\n\
             \t\t}\n\
             \t\tif (rect.y1 - rect.y0 > bh) {\n\
             \t\t\trect.y0 += (rect.y1 - rect.y0 - bh) / 2;\n\
             \t\t\trect.y1 = rect.y0 + bh;\n\
             \t\t}\n\
             \t}\n\n\
             \t/* plot the image */\n\tnsfb_plot_bitmap(nsfb,\n\t\t\t &rect,\n",
        )],
    )
}

/// `frontends/framebuffer/framebuffer.c` und `font_internal.c` als geprüfte
/// Kopien (Z83): Text in der geglätteten Schrift des Systems (c/aussehen.c);
/// die Pixelschrift bleibt für den Stil „KolibriOS“ und fehlende Zeichen.
fn framebuffer_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let datei = kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/framebuffer.c",
        "framebuffer.c",
        &[
            (
                "#include \"framebuffer/font.h\"\n",
                "#include \"framebuffer/font.h\"\n#include \"aussehen.h\"\n",
            ),
            (
                "static nsfb_t *nsfb;\n",
                "static nsfb_t *nsfb;\n\n/* ESP32-OS (H4): Fläche, in die gerade gezeichnet wird (c/ecken.c) */\nnsfb_t *ns_flaeche_jetzt(void);\nnsfb_t *ns_flaeche_jetzt(void)\n{\n\treturn nsfb;\n}\n",
            ),
            (
                "    int h = FB_FONT_HEIGHT * size;\n\n",
                "    int h = FB_FONT_HEIGHT * size;\n\n    /* ESP32-OS (Z83) */\n    if (ns_schrift_glatt()) {\n\tns_schrift_zeichnen(nsfb, fstyle, x, y, text, length);\n\treturn NSERROR_OK;\n    }\n\n",
            ),
            (
                "/** framebuffer plot operation table */\n",
                "/* ESP32-OS: Bilder unter `filter: invert()`: umkehren, zeichnen, zurück */\nstatic void umkehren(struct bitmap *bitmap, int y, int hoehe, bool alles)\n{\n\tint b, h, zeile, i, von = 0;\n\tuint8_t *p;\n\tnsfb_bbox_t c;\n\tnsfb_get_geometry((nsfb_t *)bitmap, &b, &h, NULL);\n\tnsfb_get_buffer((nsfb_t *)bitmap, &p, &zeile);\n\tif (p == NULL)\n\t\treturn;\n\t/* nur Zeilen, die zu sehen sind: Beim Rollen kommt ein Streifen dazu */\n\tif (!alles && hoehe > 0 && nsfb_plot_get_clip(nsfb, &c)) {\n\t\tconst int64_t o = (int64_t)(c.y0 - y) * h / hoehe - 2, u = (int64_t)(c.y1 - y) * h / hoehe + 2;\n\t\tvon = o < 0 ? 0 : o > h ? h : (int)o;\n\t\th = u < von ? von : u > h ? h : (int)u;\n\t}\n\tfor (p += (ptrdiff_t)von * zeile; von < h; von++, p += zeile)\n\t\tfor (i = 0; i < b; i++)\n\t\t\t((uint32_t *)p)[i] ^= 0xffffff;\n}\n\nstatic nserror ns_plot_bitmap(const struct redraw_context *ctx, struct bitmap *bitmap, int x, int y, int width, int height, colour bg, bitmap_flags_t flags)\n{\n\tnserror r;\n\tif (flags & 4)\n\t\tumkehren(bitmap, y, height, flags & 3);\n\tr = framebuffer_plot_bitmap(ctx, bitmap, x, y, width, height, bg, flags);\n\tif (flags & 4)\n\t\tumkehren(bitmap, y, height, flags & 3);\n\treturn r;\n}\n\n/** framebuffer plot operation table */\n",
            ),
            (
                "\t.bitmap = framebuffer_plot_bitmap,\n",
                "\t.bitmap = ns_plot_bitmap,\n",
            ),
        ],
    );
    lokale_aenderungen(&datei, "bild_fix.local.txt");
    datei
}

/// `content/handlers/image/image.c` als geprüfte Kopie: Ein Bild unter
/// `filter: invert()` wird umgekehrt gezeichnet (als eigenes Merkmal, denn
/// knockout.c zeichnet erst später).
fn image_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/image/image.c",
        "image_esp32os.c",
        &[(
            "\t/* do the plot */\n",
            "\t/* ESP32-OS: aus der Kopie von redraw.c, gezeichnet in framebuffer.c */\n\textern int ns_umkehren;\n\tflags |= ns_umkehren;\n\n\t/* do the plot */\n",
        )],
    )
}

fn schrift_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/font_internal.c",
        "font_internal.c",
        &[
            (
                "#include <font-ns-sans.h>\n",
                "",
            ),
            (
                "\tconst uint8_t *glyph_data;\n\tunsigned int section;\n\tunsigned int offset;\n\tuint16_t g_offset;\n\n\t/* Internal font has no glyphs beyond U+FFFF and there isn't\n\t * space to render a >4 digit codepoint; just show replacement\n\t * character. */\n\tif (ucs4 > 0xffff)\n\t\tucs4 = 0xfffd;\n\n\tswitch (style) {\n\tcase FB_BOLD_ITALIC:\n\t\tsection = fb_bold_italic_section_table[ucs4 / 256];\n\t\tif (section != 0 || ucs4 / 256 == 0) {\n\t\t\toffset = section * 256 + (ucs4 & 0xff);\n\t\t\tg_offset = fb_bold_italic_sections[offset] * 16;\n\t\t\tif (g_offset != 0) {\n\t\t\t\tglyph_data = &font_glyph_data[g_offset];\n\t\t\t\tbreak;\n\t\t\t}\n\t\t}\n\t\t/* Fall through. */\n\tcase FB_BOLD:\n\t\tsection = fb_bold_section_table[ucs4 / 256];\n\t\tif (section != 0 || ucs4 / 256 == 0) {\n\t\t\toffset = section * 256 + (ucs4 & 0xff);\n\t\t\tg_offset = fb_bold_sections[offset] * 16;\n\t\t\tif (g_offset != 0) {\n\t\t\t\tglyph_data = &font_glyph_data[g_offset];\n\t\t\t\tbreak;\n\t\t\t}\n\t\t}\n\t\t/* Fall through. */\n\tcase FB_ITALIC:\n\t\tsection = fb_italic_section_table[ucs4 / 256];\n\t\tif (section != 0 || ucs4 / 256 == 0) {\n\t\t\toffset = section * 256 + (ucs4 & 0xff);\n\t\t\tg_offset = fb_italic_sections[offset] * 16;\n\t\t\tif (g_offset != 0) {\n\t\t\t\tglyph_data = &font_glyph_data[g_offset];\n\t\t\t\tbreak;\n\t\t\t}\n\t\t}\n\t\t/* Fall through. */\n\tcase FB_REGULAR:\n\t\tsection = fb_regular_section_table[ucs4 / 256];\n\t\tif (section != 0 || ucs4 / 256 == 0) {\n\t\t\toffset = section * 256 + (ucs4 & 0xff);\n\t\t\tg_offset = fb_regular_sections[offset] * 16;\n\t\t\tif (g_offset != 0) {\n\t\t\t\tglyph_data = &font_glyph_data[g_offset];\n\t\t\t\tbreak;\n\t\t\t}\n\t\t}\n\t\t/* Fall through. */\n\tdefault:\n\t\tglyph_data = get_codepoint(ucs4, style & FB_ITALIC);\n\t\tbreak;\n\t}\n\n",
                "\tconst uint8_t *glyph_data;\n\n\t/* ESP32-OS (Z83): Pixelschrift des Systems statt der eigenen (spart\n\t * 49 KB); fett = doppelt gezeichnet, fehlende Zeichen als Nummer */\n\tif (ucs4 > 0xffff)\n\t\tucs4 = 0xfffd;\n\tif (ns_pixel_glyphe(ucs4, (style & FB_BOLD) != 0, code_point))\n\t\tglyph_data = code_point;\n\telse\n\t\tglyph_data = get_codepoint(ucs4, style & FB_ITALIC);\n\n",
            ),
            (
                "#include \"framebuffer/font.h\"\n",
                "#include \"framebuffer/font.h\"\n#include \"aussehen.h\"\n",
            ),
            (
                "bool fb_font_init(void)\n{\n",
                "bool fb_font_init(void)\n{\n\tns_schrift_start(); /* ESP32-OS (Z83) */\n",
            ),
            (
                "        size_t nxtchr = 0;\n\n\t*width = 0;\n",
                "        size_t nxtchr = 0;\n\n\tif (ns_schrift_glatt())\n\t\treturn ns_schrift_breite(fstyle, string, length, width);\n\n\t*width = 0;\n",
            ),
            (
                "        size_t nxtchr = 0;\n\tint x_pos = 0;\n",
                "        size_t nxtchr = 0;\n\tint x_pos = 0;\n\n\tif (ns_schrift_glatt())\n\t\treturn ns_schrift_stelle(fstyle, string, length, x, char_offset, actual_x);\n",
            ),
            (
                "        int last_space_idx = 0;\n\n",
                "        int last_space_idx = 0;\n\n\tif (ns_schrift_glatt())\n\t\treturn ns_schrift_umbruch(fstyle, string, length, x, char_offset, actual_x);\n\n",
            ),
        ],
    )
}

/// `frontends/framebuffer/fbtk/scroll.c` als geprüfte Kopie (Z83): schmale
/// Bildlaufleisten ohne Pfeilknöpfe, nur mit dem Schieber.
fn rollen_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/fbtk/scroll.c",
        "fbtk_scroll.c",
        &[
            (
                "#include \"widget.h\"\n",
                "#include \"widget.h\"\n#include \"aussehen.h\"\n",
            ),
            (
                "\tint vscroll;\n\tint vpos;\n\n\tnsfb_bbox_t bbox;\n\tnsfb_bbox_t rect;\n\tfbtk_widget_t *root = fbtk_get_root_widget(widget);\n\n\tfbtk_get_bbox(widget, &bbox);\n\n\tnsfb_claim(root->u.root.fb, &bbox);\n\n\trect = bbox;\n\n\t/* background */\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->bg);\n\n\t/* scroll well */\n\trect.x0 = bbox.x0 + 2;\n\trect.y0 = bbox.y0 + 1;\n\trect.x1 = bbox.x1 - 3;\n\trect.y1 = bbox.y1 - 2;\n\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->fg);\n\tnsfb_plot_rectangle(root->u.root.fb, &rect, 1, 0xFF999999, false, false);\n\n",
                "\tint vscroll;\n\tint vpos;\n\n",
            ),
            (
                "\trect.x0 = bbox.x0 + 5;\n\trect.y0 = bbox.y0 + 3 + vpos;\n\trect.x1 = bbox.x0 + widget->width - 5;\n\trect.y1 = bbox.y0 + vscroll + vpos;\n\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->bg);\n\n\tnsfb_update(root->u.root.fb, &bbox);\n\n",
                "\tns_flaeche_malen(widget, NS_ART_ROLLEN_V, NS_Z_KEINS, 0, NULL, vpos, vscroll);\n\n",
            ),
            (
                // H6: Der Griff steht, wo ihn beim Rollen der Kern zeichnet
                "\tint vscroll;\n\tint vpos;\n\n\t/* scroll bar */\n\tif ((widget->u.scroll.maximum - widget->u.scroll.minimum) > 0) {\n\t\tvscroll = ((widget->height - 4) * widget->u.scroll.thumb) /\n\t\t\t(widget->u.scroll.maximum - widget->u.scroll.minimum) ;\n\t\tvpos = ((widget->height - 4) * widget->u.scroll.position) /\n\t\t\t(widget->u.scroll.maximum - widget->u.scroll.minimum) ;\n\t} else {\n\t\tvscroll = (widget->height - 4);\n\t\tvpos = 0;\n\t}\n\n\tns_flaeche_malen(widget, NS_ART_ROLLEN_V, NS_Z_KEINS, 0, NULL, vpos, vscroll);\n",
                "\tns_flaeche_malen(widget, NS_ART_ROLLEN_V, NS_Z_KEINS, 0, NULL, widget->u.scroll.position, widget->u.scroll.maximum);\n",
            ),
            (
                "\tint hscroll;\n\tint hpos;\n\tnsfb_bbox_t bbox;\n\tnsfb_bbox_t rect;\n\tfbtk_widget_t *root = fbtk_get_root_widget(widget);\n\n\tfbtk_get_bbox(widget, &bbox);\n\n\tnsfb_claim(root->u.root.fb, &bbox);\n\n\trect = bbox;\n\n\t/* background */\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->bg);\n\n\t/* scroll well */\n\trect.x0 = bbox.x0 + 1;\n\trect.y0 = bbox.y0 + 2;\n\trect.x1 = bbox.x1 - 2;\n\trect.y1 = bbox.y1 - 3;\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->fg);\n\n\t/* scroll well outline */\n\tnsfb_plot_rectangle(root->u.root.fb, &rect, 1, 0xFF999999, false, false);\n\n",
                "\tint hscroll;\n\tint hpos;\n\n",
            ),
            (
                "\trect.x0 = bbox.x0 + 3 + hpos;\n\trect.y0 = bbox.y0 + 5;\n\trect.x1 = bbox.x0 + hscroll + hpos;\n\trect.y1 = bbox.y0 + widget->height - 5;\n\n\tnsfb_plot_rectangle_fill(root->u.root.fb, &rect, widget->bg);\n\n\tnsfb_update(root->u.root.fb, &bbox);\n\n",
                "\t/* passt die Seite in die Breite, bleibt der Streifen leer */\n\tif (hscroll >= widget->width - 4)\n\t\tns_grund_malen(widget, cbi);\n\telse\n\t\tns_flaeche_malen(widget, NS_ART_ROLLEN_H, NS_Z_KEINS, 0, NULL, hpos, hscroll);\n\n",
            ),
            (
                "\t\t\t       y + scrollu.height,\n\t\t\t       width,\n\t\t\t       height  - scrollu.height - scrolld.height);\n",
                "\t\t\t       y,\n\t\t\t       width,\n\t\t\t       height);\n",
            ),
            (
                "\tneww->u.scroll.btnul = fbtk_create_button(parent,\n\t\t\t\t\t\t  x,\n\t\t\t\t\t\t  y,\n\t\t\t\t\t\t  width,\n\t\t\t\t\t\t  scrollu.height,\n\t\t\t\t\t\t  fg,\n\t\t\t\t\t\t  &scrollu,\n\t\t\t\t\t\t  vscrollu_click,\n\t\t\t\t\t\t  neww);\n\n\tneww->u.scroll.btndr = fbtk_create_button(parent,\n\t\t\t\t\t\t  x,\n\t\t\t\t\t\t  y + height - scrolld.height,\n\t\t\t\t\t\t  width,\n\t\t\t\t\t\t  scrolld.height,\n\t\t\t\t\t\t  fg,\n\t\t\t\t\t\t  &scrolld,\n\t\t\t\t\t\t  vscrolld_click,\n\t\t\t\t\t\t  neww);\n\n",
                "",
            ),
            (
                "\tfbtk_set_pos_and_size(vscroll, x, y + scrollu.height,\n\t\t\twidth, height  - scrollu.height - scrolld.height);\n\tfbtk_set_pos_and_size(vscroll->u.scroll.btnul,\n\t\t\tx, y, width, scrollu.height);\n\tfbtk_set_pos_and_size(vscroll->u.scroll.btndr,\n\t\t\tx, y + height - scrolld.height,\n\t\t\twidth, scrolld.height);\n",
                "\tfbtk_set_pos_and_size(vscroll, x, y, width, height);\n",
            ),
            (
                "\t\t\t       x + scrolll.width,\n",
                "\t\t\t       x,\n",
            ),
            (
                "\t\t\t       width - scrolll.width - scrollr.width,\n",
                "\t\t\t       width,\n",
            ),
            (
                "\tneww->u.scroll.btnul = fbtk_create_button(parent,\n\t\t\t\t\t\t  x,\n\t\t\t\t\t\t  y,\n\t\t\t\t\t\t  scrolll.width,\n\t\t\t\t\t\t  height,\n\t\t\t\t\t\t  fg,\n\t\t\t\t\t\t  &scrolll,\n\t\t\t\t\t\t  hscrolll_click,\n\t\t\t\t\t\t  neww);\n\n\tneww->u.scroll.btndr = fbtk_create_button(parent,\n\t\t\t\t\t\t  x + width - scrollr.width,\n\t\t\t\t\t\t  y,\n\t\t\t\t\t\t  scrollr.width,\n\t\t\t\t\t\t  height,\n\t\t\t\t\t\t  fg,\n\t\t\t\t\t\t  &scrollr,\n\t\t\t\t\t\t  hscrollr_click,\n\t\t\t\t\t\t  neww);\n",
                "",
            ),
            (
                "\tfbtk_set_pos_and_size(scrollh, x + scrolll.width, y,\n\t\t\twidth - scrolll.width - scrollr.width, height);\n\tfbtk_set_pos_and_size(scrollh->u.scroll.btnul,\n\t\t\tx, y, scrolll.width, height);\n\tfbtk_set_pos_and_size(scrollh->u.scroll.btndr,\n\t\t\tx + width - scrollr.width, y,\n\t\t\tscrollr.width, height);\n",
                "\tfbtk_set_pos_and_size(scrollh, x, y, width, height);\n",
            ),
        ],
    )
}

/// `frontends/framebuffer/fbtk/text.c` als geprüfte Kopie (B8): Textfelder
/// des Frontends (Adressleiste) speichern UTF-8 – Einfügen schreibt das
/// Zeichen als 1–4 Byte (vorher ein Byte, unbekannte Tasten als 0xFF),
/// Rücktaste und Pfeiltasten gehen um ganze Zeichen.
fn text_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "frontends/framebuffer/fbtk/text.c",
        "fbtk_text.c",
        &[
            // Z83: Feld aus den Bausteinen der Oberfläche
            (
                "\t\tint y = bbox.y0 + ((fh * 3 + 2) / 4) + padding;\n",
                "\t\tint y = bbox.y0 + ((fh * 3 + 2) / 4) + padding + (widget->u.text.outline && ns_schrift_glatt() ? 2 : 0);\n",
            ),
            (
                "#include \"widget.h\"\n",
                "#include \"widget.h\"\n#include \"aussehen.h\"\n",
            ),
            (
                "\t\tnsfb_plot_rectangle_fill(root->u.root.fb, &bbox, widget->bg);\n\t}\n",
                "\t\tif (widget->u.text.outline)\n\t\t\t/* ESP32-OS (Z83): Eingabefeld (Adresse) */\n\t\t\tns_flaeche_malen(widget, NS_ART_FELD, NS_Z_KEINS, 0, NULL, 0, 0);\n\t\telse\n\t\t\tnsfb_plot_rectangle_fill(root->u.root.fb, &bbox, widget->bg);\n\t}\n",
            ),
            (
                "\t\tnsfb_plot_rectangle(root->u.root.fb, &rect, 1,\n\t\t\t\t0x00000000, false, false);\n",
                "\t\tfont_style.foreground = ns_farbe(0);\n",
            ),
            (
                // Leer zeigt die Adressleiste, was hineingehört
                "\t\tctx.plot->text(&ctx,\n\t\t\t       &font_style,\n\t\t\t       x, y,\n\t\t\t       widget->u.text.text,\n\t\t\t       widget->u.text.len);\n",
                "\t\tconst char *text = widget->u.text.text;\n\t\tif (widget->u.text.outline && widget->u.text.len == 0) {\n\t\t\ttext = ns_adresse_hinweis();\n\t\t\tfont_style.foreground = ns_farbe(2);\n\t\t}\n\
                 \t\tctx.plot->text(&ctx,\n\t\t\t       &font_style,\n\t\t\t       x, y,\n\t\t\t       text,\n\t\t\t       strlen(text));\n",
            ),
            // Adressfeld: ganz markiert (c/adressfeld.c)
            (
                "\t\t/* Call the fb text plotting, baseline is 3/4 down the font */\n\t\tconst char *text",
                "\t\tif (ns_adresse_markiert(widget)) {\n\
                 \t\t\tnsfb_bbox_t m = { x - 2, bbox.y0 + 6, x + widget->u.text.width + 2, bbox.y1 - 6 };\n\
                 \t\t\tif (m.x1 > bbox.x1 - padding)\n\t\t\t\tm.x1 = bbox.x1 - padding;\n\
                 \t\t\tnsfb_plot_rectangle_fill(root->u.root.fb, &m, ns_farbe(3));\n\t\t}\n\n\
                 \t\t/* Call the fb text plotting, baseline is 3/4 down the font */\n\t\tconst char *text",
            ),
            ("\tif (caret) {\n\t\t/* This widget has caret", "\tif (caret && !ns_adresse_markiert(widget)) {\n\t\t/* This widget has caret"),
            (
                "\t\treturn 0;\n\t}\n\n\tswitch (value) {\n",
                "\t\treturn 0;\n\t}\n\n\tif (ns_adresse_markiert(widget) && value != NSFB_KEY_LSHIFT && value != NSFB_KEY_RSHIFT) {\n\
                 \t\tns_adresse_taste(widget, value == NSFB_KEY_BACKSPACE || value == NSFB_KEY_DELETE || fbtk_keycode_to_ucs4(value, modifier) >= 32,\n\
                 \t\t\t\t value == NSFB_KEY_LEFT || value == NSFB_KEY_HOME);\n\
                 \t\tcaret_moved = value != NSFB_KEY_RETURN;\n\t}\n\n\
                 \tswitch (value) {\n",
            ),
            (
                "\t\tpen.stroke_colour = 0xFF0000FF;\n",
                "\t\tpen.stroke_colour = ns_farbe(1);\n",
            ),
            (
                "\tcase NSFB_KEY_BACKSPACE:\n\t\tif (widget->u.text.idx <= 0)\n\t\t\tbreak;\n\
                 \t\tmemmove(widget->u.text.text + widget->u.text.idx - 1,\n\
                 \t\t\t\twidget->u.text.text + widget->u.text.idx,\n\
                 \t\t\t\twidget->u.text.len - widget->u.text.idx);\n\
                 \t\twidget->u.text.idx--;\n\t\twidget->u.text.len--;\n",
                "\tcase NSFB_KEY_BACKSPACE: {\n\
                 \t\t/* ESP32-OS (B8): ein ganzes UTF-8-Zeichen */\n\
                 \t\tint n = 1;\n\
                 \t\tif (widget->u.text.idx <= 0)\n\t\t\tbreak;\n\
                 \t\twhile (n < widget->u.text.idx && (widget->u.text.text[widget->u.text.idx - n] & 0xC0) == 0x80)\n\
                 \t\t\tn++;\n\
                 \t\tmemmove(widget->u.text.text + widget->u.text.idx - n,\n\
                 \t\t\t\twidget->u.text.text + widget->u.text.idx,\n\
                 \t\t\t\twidget->u.text.len - widget->u.text.idx);\n\
                 \t\twidget->u.text.idx -= n;\n\t\twidget->u.text.len -= n;\n",
            ),
            (
                "\t\tcaret_moved = true;\n\t\tbreak;\n\n\tcase NSFB_KEY_RETURN:\n",
                "\t\tcaret_moved = true;\n\t\tbreak;\n\t}\n\n\tcase NSFB_KEY_RETURN:\n",
            ),
            (
                "\t\t\tif (modifier == FBTK_MOD_CLEAR)\n\t\t\t\twidget->u.text.idx++;\n",
                "\t\t\tif (modifier == FBTK_MOD_CLEAR) {\n\
                 \t\t\t\tdo\n\t\t\t\t\twidget->u.text.idx++;\n\
                 \t\t\t\twhile (widget->u.text.idx < widget->u.text.len &&\n\
                 \t\t\t\t       (widget->u.text.text[widget->u.text.idx] & 0xC0) == 0x80);\n\
                 \t\t\t}\n",
            ),
            (
                "\t\t\tif (modifier == FBTK_MOD_CLEAR)\n\t\t\t\twidget->u.text.idx--;\n",
                "\t\t\tif (modifier == FBTK_MOD_CLEAR) {\n\
                 \t\t\t\tdo\n\t\t\t\t\twidget->u.text.idx--;\n\
                 \t\t\t\twhile (widget->u.text.idx > 0 &&\n\
                 \t\t\t\t       (widget->u.text.text[widget->u.text.idx] & 0xC0) == 0x80);\n\
                 \t\t\t}\n",
            ),
            (
                "\t\t/* allow for new character and null */\n\
                 \t\ttemp = realloc(widget->u.text.text, widget->u.text.len + 2);\n\
                 \t\tif (temp == NULL) {\n\t\t\tbreak;\n\t\t}\n\n\
                 \t\twidget->u.text.text = temp;\n\
                 \t\tmemmove(widget->u.text.text + widget->u.text.idx + 1,\n\
                 \t\t\t\twidget->u.text.text + widget->u.text.idx,\n\
                 \t\t\t\twidget->u.text.len - widget->u.text.idx);\n\
                 \t\twidget->u.text.text[widget->u.text.idx] =\n\
                 \t\t\t\tfbtk_keycode_to_ucs4(value, modifier);\n\
                 \t\twidget->u.text.idx++;\n\t\twidget->u.text.len++;\n",
                "\t\t{\n\
                 \t\t\t/* ESP32-OS (B8): Zeichen als UTF-8; unbekannte Tasten nicht */\n\
                 \t\t\tint u = fbtk_keycode_to_ucs4(value, modifier);\n\
                 \t\t\tchar b[4];\n\t\t\tint n;\n\
                 \t\t\tif (u < 32 || u > 0x10FFFF)\n\t\t\t\tbreak;\n\
                 \t\t\tif (u < 0x80) {\n\t\t\t\tb[0] = (char)u;\n\t\t\t\tn = 1;\n\
                 \t\t\t} else if (u < 0x800) {\n\
                 \t\t\t\tb[0] = (char)(0xC0 | (u >> 6));\n\t\t\t\tb[1] = (char)(0x80 | (u & 0x3F));\n\t\t\t\tn = 2;\n\
                 \t\t\t} else if (u < 0x10000) {\n\
                 \t\t\t\tb[0] = (char)(0xE0 | (u >> 12));\n\t\t\t\tb[1] = (char)(0x80 | ((u >> 6) & 0x3F));\n\
                 \t\t\t\tb[2] = (char)(0x80 | (u & 0x3F));\n\t\t\t\tn = 3;\n\
                 \t\t\t} else {\n\
                 \t\t\t\tb[0] = (char)(0xF0 | (u >> 18));\n\t\t\t\tb[1] = (char)(0x80 | ((u >> 12) & 0x3F));\n\
                 \t\t\t\tb[2] = (char)(0x80 | ((u >> 6) & 0x3F));\n\t\t\t\tb[3] = (char)(0x80 | (u & 0x3F));\n\t\t\t\tn = 4;\n\
                 \t\t\t}\n\
                 \t\t\ttemp = realloc(widget->u.text.text, widget->u.text.len + n + 1);\n\
                 \t\t\tif (temp == NULL)\n\t\t\t\tbreak;\n\
                 \t\t\twidget->u.text.text = temp;\n\
                 \t\t\tmemmove(widget->u.text.text + widget->u.text.idx + n,\n\
                 \t\t\t\twidget->u.text.text + widget->u.text.idx,\n\
                 \t\t\t\twidget->u.text.len - widget->u.text.idx);\n\
                 \t\t\tmemcpy(widget->u.text.text + widget->u.text.idx, b, n);\n\
                 \t\t\twidget->u.text.idx += n;\n\t\t\twidget->u.text.len += n;\n\t\t}\n",
            ),
            (
                // Extremtest 12.12.: kein Text (NULL) oder kein Speicher für
                // die Kopie – leeres Feld statt strcmp/strlen auf NULL.
                "\tif (widget->u.text.text != NULL) {\n\t\tif (strcmp(widget->u.text.text, text) == 0)\n\t\t\treturn; /* text is being set to the same thing */\n\t\tfree(widget->u.text.text);\n\t}\n\twidget->u.text.text = strdup(text);\n\twidget->u.text.len = strlen(text);\n",
                "\t/* ESP32-OS: NULL als leeren Text behandeln */\n\tif (text == NULL)\n\t\ttext = \"\";\n\tif (widget->u.text.text != NULL) {\n\t\tif (strcmp(widget->u.text.text, text) == 0)\n\t\t\treturn; /* text is being set to the same thing */\n\t\tfree(widget->u.text.text);\n\t}\n\twidget->u.text.text = strdup(text);\n\t/* ESP32-OS: kein Speicher für die Kopie – Feld leer (Länge 0); Breite,\n\t * Caret und Neuzeichnen wie sonst */\n\twidget->u.text.len = (widget->u.text.text == NULL) ? 0 : strlen(text);\n",
            ),
        ],
    )
}

/// `content/handlers/html/box_textarea.c` als geprüfte Kopie (B7): nach
/// einem Tastendruck, der den Text eines Feldes ändert, „input“ ans Feld;
/// vor dem Abschicken mit der Eingabetaste „submit“ ans Formular, das ein
/// Skript abbrechen kann (c/formular.c).
fn box_textarea_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/box_textarea.c",
        "box_textarea.c",
        &[
            (
                "nserror box_textarea_keypress(html_content *html, struct box *box, uint32_t key)\n{\n",
                "/* ESP32-OS (B7): Formular-Ereignisse für Skripte (c/formular.c) */\n\
                 bool ns_formular_absenden_erlaubt(struct form *form);\n\
                 void ns_feld_eingabe_melden(struct form_control *g, const char *vorher);\n\
                 void ns_feld_vorgabe_sichern(dom_node *n);\n\
                 static nserror ns_tastendruck(html_content *html, struct box *box, uint32_t key);\n\
                 \n\
                 nserror box_textarea_keypress(html_content *html, struct box *box, uint32_t key)\n{\n\
                 \tstruct form_control *g = box->gadget;\n\
                 \tchar *vorher = g->value != NULL ? strdup(g->value) : NULL;\n\
                 \tnserror res;\n\
                 \tif (g->type == GADGET_TEXTBOX || g->type == GADGET_PASSWORD)\n\
                 \t\tns_feld_vorgabe_sichern(g->node);\n\
                 \tres = ns_tastendruck(html, box, key);\n\
                 \t/* Eingabetaste im einzeiligen Feld ändert den Text nicht;\n\
                 \t * was ein submit-Hörer setzt, ist keine Eingabe */\n\
                 \tif (g->type == GADGET_TEXTAREA || (key != NS_KEY_NL && key != NS_KEY_CR))\n\
                 \t\tns_feld_eingabe_melden(g, vorher);\n\
                 \tfree(vorher);\n\
                 \treturn res;\n\
                 }\n\
                 \n\
                 static nserror ns_tastendruck(html_content *html, struct box *box, uint32_t key)\n{\n",
            ),
            (
                "\t\tif (form) {\n\t\t\tres = form_submit(content_get_url(c),\n",
                "\t\tif (form && ns_formular_absenden_erlaubt(form)) {\n\t\t\tres = form_submit(content_get_url(c),\n",
            ),
        ],
    )
}

/// `content/handlers/html/box_construct.c` als geprüfte Kopie: Auch Verweise,
/// `<span>` und Knöpfe in einem Flex-Kasten sind eigene Kinder. NetSurf legte
/// sie als eine Textzeile zusammen – ohne Abstand, ohne Verteilen.
fn box_construct_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/box_construct.c",
        "box_construct.c",
        &[
            // K350: Zehn Kästen dauern am Board bis 0,2 s; dazwischen wirkt das Kreuz
            (
                "\t} while (++num_processed < max_processed_before_yield);\n",
                "\t\tns_zwischendurch();\n\t} while (++num_processed < max_processed_before_yield);\n",
            ),
            (
                "#include \"html/box_construct.h\"\n",
                "#include \"html/box_construct.h\"\n\nvoid ns_zwischendurch(void); /* c/spaet.c */\n",
            ),
            // Text nur für Vorleseprogramme (`clip: rect(0 0 0 0)`) bricht die Zeile nicht um
            (
                "\t\t\t(css_display == CSS_DISPLAY_INLINE ||\n\t\t\t css_display == CSS_DISPLAY_INLINE_BLOCK ||\n",
                "\t\t\t(css_display == CSS_DISPLAY_INLINE ||\n\t\t\t (css_display == CSS_DISPLAY_BLOCK && props.inline_container != NULL &&\n\t\t\t  css_computed_clip(box->style, &(css_computed_clip_rect){ 0 }) == CSS_CLIP_RECT) ||\n\t\t\t css_display == CSS_DISPLAY_INLINE_BLOCK ||\n",
            ),
            // `display: contents`: kein Kasten, die Kinder gehören zum Vorfahren
            (
                "\tstyles = box_get_style(ctx->content, props.parent_style, root_style,\n\t\t\tctx->n);\n\tif (styles == NULL)\n\t\treturn false;\n",
                "\tstyles = box_get_style(ctx->content, props.parent_style, root_style,\n\t\t\tctx->n);\n\tif (styles == NULL)\n\t\treturn false;\n\tif (!props.node_is_root && ns_computed_display_static(styles->styles[CSS_PSEUDO_ELEMENT_NONE]) == CSS_DISPLAY_RUN_IN) {\n\t\tcss_select_results_destroy(styles);\n\t\treturn true;\n\t}\n",
            ),
            // `var()` in Regeln mit Werten aus dem `style` (c/css_vorbereitung.c)
            (
                "\t\tinline_style = nscss_create_inline_style(\n",
                "\t\tdom_string *k = NULL;\n\t\tif (dom_element_get_attribute(n, corestring_dom_class, &k) == DOM_NO_ERR && k != NULL)\n\t\t\tns_css_element(dom_string_data(k), dom_string_byte_length(k));\n\t\tinline_style = nscss_create_inline_style(\n",
            ),
            (
                "\t\tdom_string_unref(s);\n\n\t\tif (inline_style == NULL)\n",
                "\t\tns_css_element(NULL, 0);\n\t\tif (k != NULL)\n\t\t\tdom_string_unref(k);\n\t\tdom_string_unref(s);\n\n\t\tif (inline_style == NULL)\n",
            ),
            ("#include \"html/form_internal.h\"\n", "#include \"html/form_internal.h\"\n#include \"ns_erzeugt.h\"\nvoid ns_css_element(const char *k, size_t n); /* c/css_vorbereitung.c */\nbool ns_kasten_voll(struct html_content *c, unsigned n);\nstatic bool ns_ende; /* ns_kasten_voll() */\n"),
            ("\tint *bctx;\t\t\t/**< talloc context */\n};\n", "\tint *bctx;\t\t\t/**< talloc context */\n\tunsigned ns_zahl; /* Elemente bisher */\n};\n"),
            // `text-transform` auch für Umlaute und andere Schriften („EINTRÄGE“);
            // was dabei länger würde, bleibt
            ("#include \"utils/ascii.h\"\n", "#include \"utils/ascii.h\"\n#include \"utils/utf8.h\"\nint ns_unicode_buchstabe(uint32_t *aus, uint32_t c, int klein); /* c/qjs/quickjs-amalgam.c */\n"),
            (
                "\tunsigned int i;\n\tif (len == 0)\n\t\treturn;\n\tswitch (tt) {\n\t\tcase CSS_TEXT_TRANSFORM_UPPERCASE:\n\t\t\tfor (i = 0; i < len; ++i)\n\t\t\t\tif ((unsigned char) s[i] < 0x80)\n\t\t\t\t\ts[i] = ascii_to_upper(s[i]);\n\t\t\tbreak;\n\t\tcase CSS_TEXT_TRANSFORM_LOWERCASE:\n\t\t\tfor (i = 0; i < len; ++i)\n\t\t\t\tif ((unsigned char) s[i] < 0x80)\n\t\t\t\t\ts[i] = ascii_to_lower(s[i]);\n\t\t\tbreak;\n\t\tcase CSS_TEXT_TRANSFORM_CAPITALIZE:\n\t\t\tif ((unsigned char) s[0] < 0x80)\n\t\t\t\ts[0] = ascii_to_upper(s[0]);\n\t\t\tfor (i = 1; i < len; ++i)\n\t\t\t\tif ((unsigned char) s[i] < 0x80 &&\n\t\t\t\t\t\tascii_is_space(s[i - 1]))\n\t\t\t\t\ts[i] = ascii_to_upper(s[i]);\n\t\t\tbreak;\n\t\tdefault:\n\t\t\tbreak;\n\t}\n",
                "\tsize_t i, l, m;\n\
                 \tfor (i = 0; i < len; i += l) {\n\
                 \t\tuint32_t z[3];\n\
                 \t\tchar neu[18];\n\
                 \t\tint k, n;\n\
                 \t\tl = utf8_next(s, len, i) - i;\n\
                 \t\tif (tt == CSS_TEXT_TRANSFORM_CAPITALIZE && i > 0 && !ascii_is_space(s[i - 1]))\n\
                 \t\t\tcontinue;\n\
                 \t\tn = ns_unicode_buchstabe(z, utf8_to_ucs4(s + i, len - i), tt == CSS_TEXT_TRANSFORM_LOWERCASE);\n\
                 \t\tfor (m = 0, k = 0; k < n; k++)\n\
                 \t\t\tm += utf8_from_ucs4(z[k], neu + m);\n\
                 \t\tif (m == l)\n\
                 \t\t\tmemcpy(s + i, neu, l);\n\
                 \t}\n",
            ),
            ("\tctx->root_box = NULL;\n", "\tctx->root_box = NULL;\n\tctx->ns_zahl = 0;\n"),
            // `position: absolute` mit `display: inline-flex` bleibt ein Flex-Kasten
            (
                "\t\tbox->type = box_map[CSS_DISPLAY_INLINE_BLOCK];\n",
                "\t\tbox->type = box_map[css_display == CSS_DISPLAY_INLINE_FLEX ? css_display : CSS_DISPLAY_INLINE_BLOCK];\n",
            ),
            // Kein Platz mehr für Kästen (c/abruf.c): Die Seite endet hier, die offenen
            // werden geschlossen wie am Schluss des Dokuments
            (
                "next_node(dom_node *n, html_content *content, bool convert_children)\n{\n\tdom_node *next = NULL;\n\tbool has_children;\n\tdom_exception err;\n\n",
                "next_node(dom_node *n, html_content *content, bool convert_children)\n\
                 {\n\
                 \tdom_node *next = NULL;\n\
                 \tbool has_children;\n\
                 \tdom_exception err;\n\
                 \n\
                 \tfor (; ns_ende; n = next) {\n\
                 \t\tnext = NULL;\n\
                 \t\tif (box_for_node(n) != NULL)\n\
                 \t\t\tbox_construct_element_after(n, content);\n\
                 \t\tif (!box_is_root(n))\n\
                 \t\t\t(void)dom_node_get_parent_node(n, &next);\n\
                 \t\tdom_node_unref(n);\n\
                 \t\tif (next == NULL)\n\
                 \t\t\treturn NULL;\n\
                 \t}\n",
            ),
            (
                "\t\t/* Find next element to process, converting text nodes as we go */\n",
                "\t\t/* Find next element to process, converting text nodes as we go */\n\t\tns_ende = ns_kasten_voll(ctx->content, ++ctx->ns_zahl);\n",
            ),
            // `rem` als Schriftgrösse: Die Wurzel war beim ersten Aufbau unbekannt
            ("\tctx.root_style = root_style;\n", "\tctx.root_style = c->unit_len_ctx.root_style = root_style;\n"),
            (
                "\t/* Handle the :before pseudo element */\n\tif (!(box->flags & IS_REPLACED)) {\n\t\tbox_construct_generate(ctx->n, ctx->content, box,\n\t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_BEFORE]);\n\t}\n",
                "\tif (props.node_is_root == false && box__containing_block_is_flex(&props) &&\n\
                 \t    (box->type == BOX_INLINE || box->type == BOX_INLINE_BLOCK || box->type == BOX_INLINE_FLEX))\n\
                 \t\tbox->type = box->type == BOX_INLINE_FLEX ? BOX_FLEX : BOX_BLOCK;\n\
                 \tif (box->type == BOX_BLOCK && box->text != NULL && box->object == NULL)\n\
                 \t\tns_ersatztext(ctx->content, box);\n\
                 \n\
                 \tns_klappzeichen(ctx->n, ctx->content, box);\n\
                 \t/* `::before` und `::after` (c/erzeugt.c); in einer Zeile erst, wenn\n\
                 \t * der Kasten darin steht */\n\
                 \tif (!(box->flags & IS_REPLACED) && box->type != BOX_INLINE)\n\
                 \t\tns_erzeugt(ctx->n, ctx->content, box, NULL,\n\
                 \t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_BEFORE], false);\n",
            ),
            (
                "\t\tassert(props.inline_container != NULL);\n\n\t\tbox_add_child(props.inline_container, box);\n",
                "\t\tassert(props.inline_container != NULL);\n\n\t\tbox_add_child(props.inline_container, box);\n\
                 \t\tif (box->type == BOX_INLINE && !(box->flags & IS_REPLACED))\n\
                 \t\t\tns_erzeugt(ctx->n, ctx->content, box, props.inline_container,\n\
                 \t\t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_BEFORE], false);\n",
            ),
            (
                "\t\tif (has_children == false ||\n\t\t\t\t(box->flags & CONVERT_CHILDREN) == 0) {\n",
                "\t\tif (has_children == false && box->type == BOX_INLINE && (box->flags & CONVERT_CHILDREN))\n\
                 \t\t\tns_erzeugt(n, content, box, props.inline_container,\n\
                 \t\t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_AFTER], true);\n\
                 \t\tif ((has_children == false && box->next == NULL) ||\n\t\t\t\t(box->flags & CONVERT_CHILDREN) == 0) {\n",
            ),
            (
                "\t\tinline_end = box_create(NULL, box->style, false,\n",
                "\t\tif (has_children && box->type == BOX_INLINE)\n\
                 \t\t\tns_erzeugt(n, content, box, props.inline_container,\n\
                 \t\t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_AFTER], true);\n\
                 \t\tinline_end = box_create(NULL, box->style, false,\n",
            ),
            (
                "\t\tbox_construct_generate(n, content, box,\n\t\t\t\tbox->styles->styles[CSS_PSEUDO_ELEMENT_AFTER]);\n",
                "\t\tns_erzeugt(n, content, box, NULL, box->styles->styles[CSS_PSEUDO_ELEMENT_AFTER], true);\n",
            ),
            (
                "\tif (convert_special_elements(ctx->n,\n\t\t\t\t     ctx->content,\n",
                "\tif (props.node_is_root == false && (ns_zugeklappt(ctx->n) ||\n\t\t\tns_ladebild(ctx->content, ctx->n, box->style, props.parent_style, props.containing_block)))\n\
                 \t\tbox->type = BOX_NONE;\n\
                 \tif (convert_special_elements(ctx->n,\n\t\t\t\t     ctx->content,\n",
            ),
            (
                "\tassert(props.containing_block != NULL);\n\n\terr = dom_characterdata_get_data(ctx->n, &content);\n",
                "\tassert(props.containing_block != NULL);\n\n\
                 \tif (ns_symbolschrift(props.parent_style) || ns_zugeklappt(ctx->n))\n\
                 \t\treturn true;\n\n\
                 \terr = dom_characterdata_get_data(ctx->n, &content);\n",
            ),
            (
                "\t\t\t\tprops.inline_container->last->space =\n\t\t\t\t\t\tUNKNOWN_WIDTH;\n",
                "\t\t\t\tns_luecke(props.inline_container->last);\n",
            ),
            (
                "\t\t\tif (box->prev != NULL)\n\t\t\t\tbox->prev->space = UNKNOWN_WIDTH;\n",
                "\t\t\tns_luecke(box->prev);\n",
            ),
        ],
    )
}

/// `content/handlers/html/layout_internal.h` als geprüfte Kopie: Die Höhe aus
/// `aspect-ratio` gilt als angegeben. `height: 100%` darin (Bild und Titel einer
/// Kachel, watson.ch) ergab sonst nur die Höhe des Inhalts.
fn layout_masse_kopie(q: &Path, ziel: &Path) {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/layout_internal.h",
        "ns_layout_masse.h",
        &[
            // „100% - 24px“ in einer Zahl (c/raster.c)
            ("#define FPCT_OF_INT_TOINT(a, b) (FIXTOINT(FDIV((a * b), F_100)))\n", "#include \"ns_raster.h\"\n#define FPCT_OF_INT_TOINT(a, b) ns_prozent(a, b, true)\n"),
            (
                "\t\t\tif (unit == CSS_UNIT_PCT) {\n\t\t\t\t*frac += FIXTOFLT(FDIV(value, F_100));\n",
                "\t\t\tif (unit == CSS_UNIT_PCT) {\n\t\t\t\t*fixed += ns_prozent(value, 0, true);\n\t\t\t\t*frac += ns_prozent(value, 10000, false) / 10000.f;\n",
            ),
            (
                "\t\tif (unit == CSS_UNIT_PCT) {\n\t\t\t*frac += FIXTOFLT(FDIV(value, F_100));\n",
                "\t\tif (unit == CSS_UNIT_PCT) {\n\t\t\t*fixed += ns_prozent(value, 0, true);\n\t\t\t*frac += ns_prozent(value, 10000, false) / 10000.f;\n",
            ),
            ("\t\t\t\t*width = FPCT_OF_INT_TOINT(\n\t\t\t\t\t\tvalue, available_width);\n", "\t\t\t\t*width = max(0, FPCT_OF_INT_TOINT(\n\t\t\t\t\t\tvalue, available_width));\n"),
            ("\t\t\t\t\t*height = FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\t\tviewport_height);\n", "\t\t\t\t\t*height = max(0, FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\t\tviewport_height));\n"),
            ("\t\t\t\t*max_width = FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tavailable_width);\n", "\t\t\t\t*max_width = max(0, FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tavailable_width));\n"),
            ("\t\t\t\tpadding[i] = FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tavailable_width);\n", "\t\t\t\tpadding[i] = max(0, FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tavailable_width));\n"),
            ("\t\t\t\tenum css_height_e cbhtype;\n", "\t\t\t\tenum css_height_e cbhtype;\n\t\t\t\tint ns_h = AUTO;\n"),
            (
                "\t\t\t\t\t\t\tcontaining_block->style,\n\t\t\t\t\t\t\t&f, &u);\n",
                "\t\t\t\t\t\t\tcontaining_block->style,\n\t\t\t\t\t\t\t&f, &u);\n\
                 \t\t\t\t\tns_h = containing_block->height;\n\
                 \t\t\t\t\tif (ns_h == AUTO && ns_verhaeltnis(containing_block, 0) > 0) {\n\
                 \t\t\t\t\t\tns_h = ns_verhaeltnis(containing_block, 0);\n\
                 \t\t\t\t\t\tcbhtype = CSS_HEIGHT_SET;\n\
                 \t\t\t\t\t}\n",
            ),
            ("\t\t\t\t\tcontaining_block->height != AUTO &&\n", "\t\t\t\t\tns_h != AUTO &&\n"),
            ("\t\t\t\t\t*height = FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tcontaining_block->height);\n", "\t\t\t\t\t*height = max(0, FPCT_OF_INT_TOINT(value,\n\t\t\t\t\t\tns_h));\n"),
        ],
    );
}

/// `content/handlers/html/layout_flex.c` als geprüfte Kopie: `gap`,
/// `justify-content` und `display: grid` (c/raster.c); Spalten so hoch wie ihr
/// Inhalt, Kinder mit `min-width: 0` dürfen schmaler werden.
fn layout_flex_kopie(q: &Path, ziel: &Path) -> PathBuf {
    layout_masse_kopie(q, ziel);
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/layout_flex.c",
        "layout_flex.c",
        &[
            // Was frei schwebt (`position: absolute`), nimmt den anderen keinen
            // Platz weg
            (
                "\t\t/* 3. Size inflexible items */\n",
                "\t\tif (lh__box_is_absolute(item->box)) {\n\
                 \t\t\titem->target_main_size = item->main_size;\n\
                 \t\t\tlayout_flex__item_freeze(line, item);\n\
                 \t\t\tcontinue;\n\
                 \t\t}\n\
                 \t\t/* 3. Size inflexible items */\n",
            ),
            (
                "\t\t\tremaining_free_main -= item->target_main_size;\n",
                "\t\t\tremaining_free_main -= lh__box_is_absolute(item->box) ? 0 : item->target_main_size;\n",
            ),
            // `order` (reihenfolge() in c/css_vorbereitung.c)
            (
                "\t\tlayout_flex__base_and_main_sizes(ctx, item, available_width);\n\t}\n}\n",
                "\t\tlayout_flex__base_and_main_sizes(ctx, item, available_width);\n\t}\n\n\tfor (size_t k = 1; k < i && !ns_ist_raster(flex); k++) {\n\t\tstruct flex_item_data d = ctx->item.data[k];\n\t\tconst int r = ns_reihe(d.box);\n\t\tsize_t j = k;\n\n\t\tfor (; j > 0 && ns_reihe(ctx->item.data[j - 1].box) > r; j--)\n\t\t\tctx->item.data[j] = ctx->item.data[j - 1];\n\t\tctx->item.data[j] = d;\n\t}\n}\n",
            ),
            (
                "static void layout_flex_ctx__populate_item_data(\n",
                "static int ns_reihe(const struct box *b)\n{\n\tint v;\n\n\tif (b->style == NULL)\n\t\treturn 0;\n\tv = (css_computed_break_before(b->style) - CSS_BREAK_BEFORE_AUTO) * 9 + css_computed_break_after(b->style) - CSS_BREAK_AFTER_AUTO;\n\treturn v > 40 ? v - 81 : v;\n}\n\nstatic void layout_flex_ctx__populate_item_data(\n",
            ),
            // `aspect-ratio`
            ("\tavailable_width = min(available_width, flex->width);\n", "\tflex->height = flex->height == AUTO && ns_verhaeltnis(flex, 0) > 0 ? max(ns_verhaeltnis(flex, 0), min_height) : flex->height;\n\n\tavailable_width = min(available_width, flex->width);\n"),
            // `flex: none`: auch breiter als der Kasten
            ("\t\titem->base_size = min(item->base_size, available_width);\n", "\t\tif (item->shrink != 0)\n\t\t\titem->base_size = min(item->base_size, available_width);\n"),
            (
                "#include \"html/layout_internal.h\"\n",
                "#include \"ns_raster.h\"\n#include \"ns_layout_masse.h\"\n#include \"html/form_internal.h\"\n#include \"desktop/scrollbar.h\"\n\
                 \n\
                 /* Bild mit eigener Grösse */\n\
                 static bool ns_bild(const struct box *b)\n\
                 {\n\
                 \treturn b->object != NULL && !(b->flags & REPLACE_DIM) && content_get_type(b->object) != CONTENT_HTML;\n\
                 }\n",
            ),
            (
                "\tint used_main_size;\n\tint main_auto_margin_count;\n",
                "\tint used_main_size;\n\
                 \tint main_auto_margin_count;\n\
                 \tint ns_zahl, ns_luecken; /* Kinder im Fluss, Abstände dazwischen */\n",
            ),
            (
                "\tenum css_flex_wrap_e wrap;\n\n\tstruct flex_items {\n",
                "\tenum css_flex_wrap_e wrap;\n\
                 \tint ns_abstand, ns_quer; /* `gap` in der Hauptrichtung, zwischen Zeilen */\n\
                 \n\
                 \tstruct flex_items {\n",
            ),
            (
                "\tint content_min_width = b->min_width;\n",
                "\tint content_min_width = item->ns_min = ns_kleinste(ctx, item);\n",
            ),
            (
                "\tint target_main_size;\n\tint base_size;\n",
                "\tint target_main_size;\n\
                 \tint base_size;\n\
                 \tint ns_min; /* ns_kleinste */\n\
                 \tbool ns_offen; /* ns_messen */\n\
                 \tint ns_hoch; /* Zeilen im Raster */\n",
            ),
            (
                "\t\titem->box = b;\n",
                "\t\titem->box = b;\n\
                 \t\tns_bild_masse(ctx, item, available_width);\n",
            ),
            (
                "\tcase BOX_BLOCK:\n\t\tsuccess = layout_block_context(b, -1, ctx->content);\n",
                "\tcase BOX_BLOCK:\n\
                 \t\t/* Höhe des Bilds zur Breite, die es bekommt */\n\
                 \t\tif (ns_bild(b) && lh__box_size_cross_is_auto(true, b))\n\
                 \t\t\tb->height = AUTO;\n\
                 \t\tsuccess = layout_block_context(b, -1, ctx->content);\n",
            ),
            (
                "\t\t\tb->width = min(max(content_min_width, available_width),\n\t\t\t\t\tcontent_max_width);\n\t\t\tb->width -= lh__delta_outer_width(b);\n\t\t}\n\n\t\tif (!layout_flex_item(ctx, item, b->width)) {\n",
                "\t\t\tb->width = ns_gestreckt(ctx, b) && !ns_starr(b) ? available_width :\n\
                 \t\t\t\t\tmin(max(content_min_width, available_width), content_max_width);\n\
                 \t\t\tb->width = ns_grenzen(b->width - lh__delta_outer_width(b), item->min_cross, item->max_cross);\n\
                 \t\t}\n\
                 \n\
                 \t\tif (!ns_messen(ctx, item)) {\n",
            ),
            (
                "\t\t\t\t\tlh__delta_outer_width(b);\n\n\t\t\tif (!layout_flex_item(ctx, item, b->width)) {\n",
                "\t\t\t\t\tlh__delta_outer_width(b);\n\
                 \n\
                 \t\t\tif (!ns_messen(ctx, item)) {\n",
            ),
            (
                "\t\tint target_main_size = item->target_main_size;\n\n",
                "\t\tint target_main_size = item->target_main_size;\n\
                 \t\tconst int ns_rand = lh__delta_outer_main(ctx->flex, item->box);\n\
                 \n",
            ),
            (
                "\t\t    target_main_size > item->max_main) {\n\t\t\ttarget_main_size = item->max_main;\n",
                "\t\t    target_main_size > item->max_main + ns_rand) {\n\
                 \t\t\ttarget_main_size = item->max_main + ns_rand;\n",
            ),
            (
                "\t\tif (target_main_size < item->min_main) {\n\t\t\ttarget_main_size = item->min_main;\n",
                "\t\tif (target_main_size < item->min_main + ns_rand) {\n\
                 \t\t\ttarget_main_size = item->min_main + ns_rand;\n",
            ),
            (
                "\titem->base_size += delta_outer_main;\n",
                "\t/* untereinander: nie niedriger als der Inhalt (`min-height: auto`) */\n\
                 \tif (ctx->horizontal == false && item->min_main < b->height &&\n\
                 \t    css_computed_overflow_y(b->style) == CSS_OVERFLOW_VISIBLE)\n\
                 \t\titem->min_main = b->height;\n\
                 \n\
                 \titem->base_size += delta_outer_main;\n",
            ),
            (
                "\t\t    pos_main + used_main <= ctx->available_main ||\n",
                "\t\t    pos_main + used_main + (line->ns_zahl > 0 ? ctx->ns_abstand : 0) <= ctx->available_main ||\n",
            ),
            (
                "\t\t\t\tline->main_size += item->main_size;\n\t\t\t\tused_main += pos_main;\n",
                "\t\t\t\tint luecke = line->ns_zahl++ > 0 ? ctx->ns_abstand : 0;\n\
                 \t\t\t\tline->ns_luecken += luecke;\n\
                 \t\t\t\tline->main_size += item->main_size + luecke;\n\
                 \t\t\t\tused_main += pos_main + luecke;\n",
            ),
            (
                "\t\tif (target_main_size < item->box->min_width) {\n\t\t\ttarget_main_size = item->box->min_width;\n",
                "\t\tif (ctx->horizontal && target_main_size < item->ns_min) {\n\
                 \t\t\ttarget_main_size = item->ns_min;\n",
            ),
            (
                "\tgrow = (line->main_size < available_main);\n",
                "\tgrow = (line->main_size < available_main);\n\tavailable_main -= line->ns_luecken;\n",
            ),
            (
                "\tint extra_remainder = 0;\n\tint extra = 0;\n\n\tif (ctx->main_reversed) {\n",
                "\tint extra_remainder = 0;\n\
                 \tint extra = 0;\n\
                 \tint ns_richtung = ctx->main_reversed ? -1 : 1, ns_vorn = 0, ns_dazwischen = ctx->ns_abstand;\n\
                 \n\
                 \tif (ctx->main_reversed) {\n",
            ),
            // Umgekehrt beginnt es am Ende des Inhalts. Steht die Höhe noch
            // nicht fest, sind es die Kästen (NetSurf rechnete mit AUTO: Alles
            // lag weit über der Seite); der Innenabstand vorn zählt dazu.
            (
                "\t\tmain_pos = lh__box_size_main(ctx->horizontal, ctx->flex) -\n\t\t\t\tmain_pos;\n",
                "\t\tint gross = lh__box_size_main(ctx->horizontal, ctx->flex);\n\
                 \t\tif (gross == AUTO) {\n\
                 \t\t\tgross = line->ns_luecken;\n\
                 \t\t\tfor (size_t i = line->first; i < item_count; i++) {\n\
                 \t\t\t\tstruct box *b = ctx->item.data[i].box;\n\
                 \t\t\t\tif (!lh__box_is_absolute(b))\n\
                 \t\t\t\t\tgross += lh__box_size_main(ctx->horizontal, b) + lh__delta_outer_main(ctx->flex, b);\n\
                 \t\t\t}\n\
                 \t\t\tif (ctx->available_main != AUTO && ctx->available_main > gross)\n\
                 \t\t\t\tgross = ctx->available_main;\n\
                 \t\t}\n\
                 \t\tmain_pos = ctx->flex->padding[ctx->horizontal ? LEFT : TOP] + gross;\n",
            ),
            (
                "\t    ctx->available_main > line->used_main_size) {\n\t\tif (line->main_auto_margin_count > 0) {\n\t\t\textra = ctx->available_main - line->used_main_size;\n",
                "\t    ctx->available_main > line->used_main_size + line->ns_luecken) {\n\
                 \t\t/* `justify-content` */\n\
                 \t\tint frei = ctx->available_main - line->used_main_size - line->ns_luecken, n = line->ns_zahl;\n\
                 \t\tif (line->main_auto_margin_count == 0 && n > 0)\n\
                 \t\t\tswitch (css_computed_justify_content(ctx->flex->style)) {\n\
                 \t\t\tcase CSS_JUSTIFY_CONTENT_FLEX_END: ns_vorn = frei; break;\n\
                 \t\t\tcase CSS_JUSTIFY_CONTENT_CENTER: ns_vorn = frei / 2; break;\n\
                 \t\t\tcase CSS_JUSTIFY_CONTENT_SPACE_BETWEEN: ns_dazwischen += n > 1 ? frei / (n - 1) : 0; break;\n\
                 \t\t\tcase CSS_JUSTIFY_CONTENT_SPACE_AROUND: ns_vorn = frei / n / 2; ns_dazwischen += frei / n; break;\n\
                 \t\t\tcase CSS_JUSTIFY_CONTENT_SPACE_EVENLY: ns_vorn = frei / (n + 1); ns_dazwischen += frei / (n + 1); break;\n\
                 \t\t\tdefault: break;\n\
                 \t\t\t}\n\
                 \t\tif (line->main_auto_margin_count > 0) {\n\
                 \t\t\textra = frei;\n",
            ),
            (
                "\tfor (size_t i = line->first; i < item_count; i++) {\n\t\tenum box_side main_end = ",
                "\tmain_pos += ns_richtung * ns_vorn;\n\
                 \tfor (size_t i = line->first; i < item_count; i++) {\n\
                 \t\tenum box_side main_end = ",
            ),
            (
                "\t\tNSLOG(flex, ERROR, \"box %p: layout failed\", b);\n\t}\n\n\treturn success;\n}\n",
                "\t\tNSLOG(flex, ERROR, \"box %p: layout failed\", b);\n\
                 \t}\n\
                 \n\
                 \treturn success;\n\
                 }\n\
                 \n\
                 /* Wird nie gestreckt: Bilder verzerrten sich, Kästchen und Optionsfelder auch */\n\
                 static bool ns_starr(const struct box *b)\n\
                 {\n\
                 \treturn ns_bild(b) || (b->gadget != NULL && (b->gadget->type == GADGET_CHECKBOX || b->gadget->type == GADGET_RADIO));\n\
                 }\n\
                 \n\
                 static int ns_grenzen(int m, int kleinst, int hoechst)\n\
                 {\n\
                 \tif (hoechst >= 0 && m > hoechst)\n\
                 \t\tm = hoechst;\n\
                 \treturn max(m, max(kleinst, 0));\n\
                 }\n\
                 \n\
                 /* Höhe von `n` Zeilen ab `line` */\n\
                 static int ns_zeilen(const struct flex_ctx *ctx, const struct flex_line_data *line, int n)\n\
                 {\n\
                 \tint h = line->cross_size;\n\
                 \twhile (--n > 0)\n\
                 \t\th += ctx->ns_quer + (++line)->cross_size;\n\
                 \treturn h;\n\
                 }\n\
                 \n\
                 /* `align-self`; mit Aussenabstand `auto` gilt der (layout_flex__place_line_items_cross) */\n\
                 static enum css_align_self_e ns_lage(const struct flex_ctx *ctx, const struct box *b)\n\
                 {\n\
                 \treturn b->margin[ctx->horizontal ? TOP : LEFT] == AUTO || b->margin[ctx->horizontal ? BOTTOM : RIGHT] == AUTO ?\n\
                 \t\t\tCSS_ALIGN_SELF_FLEX_START : lh__box_align_self(ctx->flex, b);\n\
                 }\n\
                 \n\
                 /* Untereinander so breit wie der Kasten? */\n\
                 static bool ns_gestreckt(const struct flex_ctx *ctx, const struct box *b)\n\
                 {\n\
                 \treturn !ctx->horizontal && ctx->wrap == CSS_FLEX_WRAP_NOWRAP && b->type != BOX_TABLE && ns_lage(ctx, b) == CSS_ALIGN_SELF_STRETCH;\n\
                 }\n\
                 \n\
                 /* Masse eines Bilds aus seinen Angaben, im Verhältnis (layout.c) */\n\
                 void layout_get_object_dimensions(struct box *box, int *width, int *height, int min_width, int max_width, int min_height, int max_height);\n\
                 static void ns_bild_masse(const struct flex_ctx *ctx, const struct flex_item_data *item, int breite)\n\
                 {\n\
                 \tstruct box *b = item->box;\n\
                 \tconst bool w = ctx->horizontal;\n\
                 \tconst int min_b = w ? item->min_main : item->min_cross, max_b = w ? item->max_main : item->max_cross;\n\
                 \tif (!ns_bild(b))\n\
                 \t\treturn;\n\
                 \tif (b->width == AUTO && b->height == AUTO && ns_gestreckt(ctx, b))\n\
                 \t\tb->width = ns_grenzen(breite - lh__delta_outer_width(b), min_b, max_b);\n\
                 \tlayout_get_object_dimensions(b, &b->width, &b->height, min_b, max_b,\n\
                 \t\t\tw ? item->min_cross : item->min_main, w ? item->max_cross : item->max_main);\n\
                 }\n\
                 \n\
                 /* Schmalste Breite: der Inhalt, aber nie mehr, als die Seite dem Kind gibt */\n\
                 static int ns_kleinste(const struct flex_ctx *ctx, const struct flex_item_data *item)\n\
                 {\n\
                 \tconst struct box *b = item->box;\n\
                 \tconst int rand = lh__delta_outer_width(b), hoechst = ctx->horizontal ? item->max_main : item->max_cross;\n\
                 \tint m = ns_inhalt_min(b);\n\
                 \tif (b->width != AUTO)\n\
                 \t\tm = min(m, b->width + rand);\n\
                 \treturn hoechst > 0 ? min(m, hoechst + rand) : m;\n\
                 }\n\
                 \n\
                 /* Jede Ebene misst ihre Kinder und legt sie danach in der endgültigen Höhe\n\
                 \x20* aus. Ohne Merken verdoppelt das die Arbeit mit jeder Ebene. Darum steht die\n\
                 \x20* natürliche Höhe (rows) bei der Breite (columns) am Kasten; NetSurf braucht\n\
                 \x20* beide nur für Tabellen. start_column: Durchgang; ungerade, solange der\n\
                 \x20* Inhalt in der natürlichen Höhe liegt. */\n\
                 static unsigned ns_gang = 1;\n\
                 \n\
                 void ns_flex_neuer_gang(void)\n\
                 {\n\
                 \tns_gang += 2;\n\
                 }\n\
                 \n\
                 static bool ns_merkbar(const struct box *b)\n\
                 {\n\
                 \treturn (b->type == BOX_BLOCK || b->type == BOX_FLEX) &&\n\
                 \t       css_computed_overflow_x(b->style) <= CSS_OVERFLOW_HIDDEN && css_computed_overflow_y(b->style) <= CSS_OVERFLOW_HIDDEN;\n\
                 }\n\
                 \n\
                 static bool ns_messen(const struct flex_ctx *ctx, struct flex_item_data *item)\n\
                 {\n\
                 \tstruct box *b = item->box;\n\
                 \tconst bool merken = b->height == AUTO && ns_merkbar(b);\n\
                 \titem->ns_offen = false;\n\
                 \tif (merken && (b->start_column | 1) == ns_gang && b->columns == (unsigned)b->width) {\n\
                 \t\titem->ns_offen = !(b->start_column & 1);\n\
                 \t\tb->height = b->rows;\n\
                 \t\treturn true;\n\
                 \t}\n\
                 \tif (!layout_flex_item(ctx, item, b->width))\n\
                 \t\treturn false;\n\
                 \tif (merken) {\n\
                 \t\tb->start_column = ns_gang;\n\
                 \t\tb->columns = b->width;\n\
                 \t\tb->rows = b->height;\n\
                 \t}\n\
                 \treturn true;\n\
                 }\n\
                 \n\
                 /* Höhe für den nächsten Flex-Kasten; AUTO: aus seinem Inhalt */\n\
                 static int ns_hoehe = AUTO;\n\
                 \n\
                 /* Gestreckt oder gewachsen: neu auslegen. Ein Flex-Kasten verteilt seinen\n\
                 \x20* Inhalt in dieser Höhe, statt wieder so hoch zu werden wie er. */\n\
                 static bool ns_auf_hoehe(const struct flex_ctx *ctx, struct flex_item_data *item)\n\
                 {\n\
                 \tstruct box *b = item->box;\n\
                 \tbool gut;\n\
                 \tif (ns_merkbar(b))\n\
                 \t\tb->start_column &= ~1u;\n\
                 \titem->ns_offen = false;\n\
                 \tns_hoehe = b->type == BOX_FLEX ? b->height : AUTO;\n\
                 \tgut = layout_flex_item(ctx, item, b->width);\n\
                 \tns_hoehe = AUTO;\n\
                 \treturn gut;\n\
                 }\n\
                 \n\
                 /* Nur gemessen, und der Inhalt liegt noch wie in einer anderen Höhe */\n\
                 static bool ns_nachholen(const struct flex_ctx *ctx, struct flex_item_data *item)\n\
                 {\n\
                 \tstruct box *b = item->box;\n\
                 \tconst int hoehe = b->height;\n\
                 \tif (!item->ns_offen)\n\
                 \t\treturn true;\n\
                 \tb->height = AUTO;\n\
                 \tb->start_column |= 1;\n\
                 \tif (!layout_flex_item(ctx, item, b->width))\n\
                 \t\treturn false;\n\
                 \tb->height = hoehe;\n\
                 \treturn true;\n\
                 }\n",
            ),
            (
                "\t\t\tflex, flex->style, NULL, &flex->height,\n\t\t\tNULL, NULL, &max_height, &min_height,\n\t\t\tflex->margin, flex->padding, flex->border);\n",
                "\t\t\tflex, flex->style, NULL, &flex->height,\n\t\t\tNULL, NULL, &max_height, &min_height,\n\t\t\tflex->margin, flex->padding, flex->border);\n\
                 \tif (ns_hoehe != AUTO)\n\
                 \t\tflex->height = ns_hoehe;\n\
                 \tns_hoehe = AUTO;\n",
            ),
            (
                "\t\tcross_free_space = line->cross_size + extra - *box_size_cross -\n",
                "\t\tcross_free_space = ns_zeilen(ctx, line, item->ns_hoch) + extra * max(item->ns_hoch, 1) - *box_size_cross -\n",
            ),
            // Eine einzige Zeile ist so hoch wie ihr Behälter, auch wenn mehr
            // darin steht: Die Mitte bleibt seine Mitte (Knöpfe auf go.dev)
            (
                "\t\tswitch (lh__box_align_self(ctx->flex, b)) {\n",
                "\t\tif (ctx->horizontal && ctx->wrap == CSS_FLEX_WRAP_NOWRAP && ctx->flex->height != AUTO && ctx->available_cross == ctx->flex->height &&\n\
                 \t\t\t\tctx->available_cross < line->cross_size && !ns_ist_raster(ctx->flex) &&\n\
                 \t\t\t\t(ns_lage(ctx, b) == CSS_ALIGN_SELF_CENTER || ns_lage(ctx, b) == CSS_ALIGN_SELF_FLEX_END))\n\
                 \t\t\tcross_free_space += ctx->available_cross - line->cross_size;\n\
                 \n\
                 \t\tswitch (ns_lage(ctx, b)) {\n",
            ),
            (
                "\t\t\tif (lh__box_size_cross_is_auto(ctx->horizontal, b)) {\n\t\t\t\t*box_size_cross += cross_free_space;\n\n\t\t\t\t/* Relayout children for stretch. */\n\t\t\t\tif (!layout_flex_item(ctx, item, b->width)) {\n",
                "\t\t\tif (cross_free_space != 0 && !ns_starr(b) && !lh__box_is_absolute(b) &&\n\
                 \t\t\t    lh__box_size_cross_is_auto(ctx->horizontal, b)) {\n\
                 \t\t\t\t/* Knopf und Liste behalten ihre Schrift in der Mitte */\n\
                 \t\t\t\tif (ctx->horizontal && b->gadget != NULL && cross_free_space > 0 &&\n\
                 \t\t\t\t    (b->gadget->type == GADGET_SUBMIT || b->gadget->type == GADGET_RESET ||\n\
                 \t\t\t\t     b->gadget->type == GADGET_BUTTON || b->gadget->type == GADGET_SELECT)) {\n\
                 \t\t\t\t\tb->padding[TOP] += cross_free_space / 2;\n\
                 \t\t\t\t\tb->padding[BOTTOM] += cross_free_space - cross_free_space / 2;\n\
                 \t\t\t\t} else {\n\
                 \t\t\t\t\t*box_size_cross = ns_grenzen(*box_size_cross + cross_free_space, item->min_cross, item->max_cross);\n\
                 \t\t\t\t}\n\
                 \n\
                 \t\t\t\t/* Relayout children for stretch. */\n\
                 \t\t\t\tif (!ns_auf_hoehe(ctx, item)) {\n",
            ),
            (
                "\t\t\t\t\tline->pos + cross_free_space / 2 +\n\t\t\t\t\tlh__non_auto_margin(b, cross_start) +\n\t\t\t\t\tb->border[cross_start].width;\n\t\t\tbreak;\n\t\t}\n",
                "\t\t\t\t\tline->pos + cross_free_space / 2 +\n\
                 \t\t\t\t\tlh__non_auto_margin(b, cross_start) +\n\
                 \t\t\t\t\tb->border[cross_start].width;\n\
                 \t\t\tbreak;\n\
                 \t\t}\n\
                 \t\t/* `margin: 0 auto` */\n\
                 \t\tif (cross_free_space > 0 && b->margin[cross_start] == AUTO)\n\
                 \t\t\t*box_pos_cross += cross_free_space / (b->margin[ctx->horizontal ? BOTTOM : RIGHT] == AUTO ? 2 : 1);\n\
                 \t\tif (!ns_nachholen(ctx, item))\n\
                 \t\t\treturn;\n",
            ),
            (
                "\t\tbox_size_main = lh__box_size_main(ctx->horizontal, b);\n",
                "\t\t/* untereinander wachsen (`flex: 1`), wo die Höhe feststeht */\n\
                 \t\tif (ctx->horizontal == false && ctx->available_main != AUTO && !lh__box_is_absolute(b)) {\n\
                 \t\t\tint hoehe = item->target_main_size - lh__delta_outer_height(b);\n\
                 \t\t\tif (b->height < hoehe && !ns_starr(b)) {\n\
                 \t\t\t\tb->height = hoehe;\n\
                 \t\t\t\tif (b->type == BOX_FLEX && !ns_auf_hoehe(ctx, item))\n\
                 \t\t\t\t\treturn false;\n\
                 \t\t\t}\n\
                 \t\t}\n\
                 \n\
                 \t\tbox_size_main = lh__box_size_main(ctx->horizontal, b);\n",
            ),
            (
                "\t\t\tmain_pos += post_multiplier *\n\t\t\t\t\t(extra_total + box_size_main +\n\t\t\t\t\t lh__delta_outer_main(ctx->flex, b));\n",
                "\t\t\tmain_pos += post_multiplier *\n\
                 \t\t\t\t\t(extra_total + box_size_main +\n\
                 \t\t\t\t\t lh__delta_outer_main(ctx->flex, b));\n\
                 \t\t\tmain_pos += ns_richtung * ns_dazwischen;\n",
            ),
            (
                "\t\tline_pos += pre_multiplier * line->cross_size;\n",
                "\t\tline_pos += pre_multiplier * (line->cross_size + (i > 0 ? ctx->ns_quer : 0));\n",
            ),
            (
                "\t\tline_pos += post_multiplier * line->cross_size +\n",
                "\t\tline_pos += post_multiplier * (line->cross_size + ctx->ns_quer) +\n",
            ),
            (
                "/**\n * Layout a flex container.\n",
                "/* Kinder nach Zeilen; in einer Zeile bleibt ihre Reihenfolge */\n\
                 static bool ns_ordnen(struct flex_ctx *ctx, struct ns_zelle *z, int zeilen)\n\
                 {\n\
                 \tconst size_t n = ctx->item.count;\n\
                 \tstruct flex_item_data *d;\n\
                 \tstruct ns_zelle *y;\n\
                 \tsize_t i = 1, k = 0;\n\
                 \tint r;\n\
                 \twhile (i < n && z[i].zeile >= z[i - 1].zeile)\n\
                 \t\ti++;\n\
                 \tif (i >= n)\n\
                 \t\treturn true;\n\
                 \td = malloc(n * sizeof *d);\n\
                 \ty = malloc(n * sizeof *y);\n\
                 \tif (d != NULL && y != NULL) {\n\
                 \t\tfor (r = 0; r < zeilen; r++)\n\
                 \t\t\tfor (i = 0; i < n; i++)\n\
                 \t\t\t\tif (z[i].zeile == r) {\n\
                 \t\t\t\t\td[k] = ctx->item.data[i];\n\
                 \t\t\t\t\ty[k++] = z[i];\n\
                 \t\t\t\t}\n\
                 \t\tmemcpy(ctx->item.data, d, k * sizeof *d);\n\
                 \t\tmemcpy(z, y, k * sizeof *y);\n\
                 \t}\n\
                 \tfree(d);\n\
                 \tfree(y);\n\
                 \treturn k == n;\n\
                 }\n\
                 \n\
                 /* `display: grid`: jedes Kind in seine Zelle (c/raster.c) */\n\
                 static bool ns_raster_legen(struct flex_ctx *ctx, int breite)\n\
                 {\n\
                 \tconst struct box *flex = ctx->flex;\n\
                 \tstruct ns_zelle *z = calloc(ctx->item.count + 1, sizeof *z);\n\
                 \tbool mitte = ns_raster_mitte(flex), gut;\n\
                 \tint zeilen = z != NULL ? ns_raster(flex, ctx->unit_len_ctx, breite, z) : -1, k, fehlt;\n\
                 \tsize_t i;\n\
                 \n\
                 \tgut = zeilen > 0 && ns_ordnen(ctx, z, zeilen);\n\
                 \tfor (i = 0, k = 0; gut && k < zeilen; k++) {\n\
                 \t\tgut = layout_flex_ctx__ensure_line(ctx);\n\
                 \t\tif (!gut)\n\
                 \t\t\tbreak;\n\
                 \t\tctx->line.data[ctx->line.count].first = i;\n\
                 \t\tfor (; i < ctx->item.count && z[i].zeile <= k; i++)\n\
                 \t\t\tctx->line.data[ctx->line.count].count++;\n\
                 \t\tctx->line.count++;\n\
                 \t}\n\
                 \tfor (i = 0; gut && i < ctx->item.count; i++) {\n\
                 \t\tstruct flex_item_data *item = &ctx->item.data[i];\n\
                 \t\tstruct box *b = item->box;\n\
                 \t\tstruct flex_line_data *line = &ctx->line.data[z[i].zeile];\n\
                 \t\tbool fest = lh__box_is_absolute(b), links = b->margin[LEFT] == AUTO, rechts = b->margin[RIGHT] == AUTO;\n\
                 \t\tint rand = lh__delta_outer_width(b), aussen = z[i].breite, x = z[i].x, selbst = ns_raster_selbst(b);\n\
                 \t\tbool ende = links || selbst == 2, mittig = selbst ? selbst == 3 : mitte;\n\
                 \t\tcss_fixed l = 0;\n\
                 \t\tcss_unit e = CSS_UNIT_PX;\n\
                 \n\
                 \t\tif (fest) {\n\
                 \t\t\taussen = item->main_size;\n\
                 \t\t} else if (css_computed_width(b->style, &l, &e) == CSS_WIDTH_SET && e == CSS_UNIT_PCT) {\n\
                 \t\t\t/* Prozent der Zelle, nicht des Rasters */\n\
                 \t\t\tlayout_find_dimensions(ctx->unit_len_ctx, z[i].breite, -1, b, b->style, &b->width,\n\
                 \t\t\t\t\tNULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);\n\
                 \t\t\taussen = b->width + rand;\n\
                 \t\t} else if (b->width != AUTO || mittig || (selbst && selbst != 4) || links || rechts || lh__box_is_object(b) || ns_starr(b)) {\n\
                 \t\t\taussen = min(item->main_size, z[i].breite);\n\
                 \t\t}\n\
                 \t\tif (item->max_main > 0)\n\
                 \t\t\taussen = min(aussen, item->max_main + rand);\n\
                 \t\tif (!fest && aussen < z[i].breite) {\n\
                 \t\t\tif (ende || mittig)\n\
                 \t\t\t\tx += (z[i].breite - aussen) / (rechts || !ende ? 2 : 1);\n\
                 \t\t}\n\
                 \t\tb->width = max(aussen - rand, 0);\n\
                 \t\tgut = ns_messen(ctx, item);\n\
                 \t\tb->x = flex->padding[LEFT] + x + lh__non_auto_margin(b, LEFT) + b->border[LEFT].width;\n\
                 \t\titem->ns_hoch = z[i].hoch;\n\
                 \t\tif (!fest && z[i].hoch == 1)\n\
                 \t\t\tline->cross_size = max(line->cross_size, b->height + lh__delta_outer_height(b));\n\
                 \t}\n\
                 \t/* über mehrere Zeilen: Was fehlt, bekommen alle oder die mit `fr` */\n\
                 \tfor (i = 0; gut && i < ctx->item.count; i++) {\n\
                 \t\tstruct box *b = ctx->item.data[i].box;\n\
                 \t\tfehlt = z[i].hoch > 1 ? b->height + lh__delta_outer_height(b) - ns_zeilen(ctx, &ctx->line.data[z[i].zeile], z[i].hoch) : 0;\n\
                 \t\tif (fehlt > 0) {\n\
                 \t\t\tint k, fr = ns_zeile_fr(flex, z[i].zeile, z[i].hoch);\n\
                 \t\t\tfor (k = 0; k < z[i].hoch; k++)\n\
                 \t\t\t\tctx->line.data[z[i].zeile + k].cross_size += fr < 0 ? fehlt * (k + 1) / z[i].hoch - fehlt * k / z[i].hoch : z[i].zeile + k == fr ? fehlt : 0;\n\
                 \t\t}\n\
                 \t}\n\
                 \tfor (i = 0; i < ctx->line.count; i++)\n\
                 \t\tctx->cross_size += ctx->line.data[i].cross_size;\n\
                 \tfree(z);\n\
                 \treturn gut;\n\
                 }\n\
                 \n\
                 /**\n\
                  * Layout a flex container.\n",
            ),
            (
                "\t/* Place items onto lines. */\n\tsuccess = layout_flex__collect_items_into_lines(ctx);\n\tif (!success) {\n\t\tgoto cleanup;\n\t}\n",
                "\tctx->ns_abstand = ns_abstand(flex, ctx->unit_len_ctx, !ctx->horizontal);\n\
                 \tctx->ns_quer = ns_abstand(flex, ctx->unit_len_ctx, ctx->horizontal);\n\
                 \t/* Platz nach `min-height`, wenn die Höhe sonst offen ist */\n\
                 \tif (ctx->horizontal && ctx->available_cross == AUTO && min_height > 0)\n\
                 \t\tctx->available_cross = min_height;\n\
                 \telse if (!ctx->horizontal && ctx->available_main == AUTO && min_height > 0 && ctx->wrap == CSS_FLEX_WRAP_NOWRAP)\n\
                 \t\tctx->available_main = min_height;\n\
                 \n\
                 \t/* Place items onto lines. */\n\
                 \tsuccess = ns_ist_raster(flex) ? ns_raster_legen(ctx, available_width) : layout_flex__collect_items_into_lines(ctx);\n\
                 \tif (!success) {\n\
                 \t\tgoto cleanup;\n\
                 \t}\n\
                 \tif (ctx->line.count > 1)\n\
                 \t\tctx->cross_size += ctx->ns_quer * (int)(ctx->line.count - 1);\n",
            ),
        ],
    )
}

/// `content/handlers/html/layout.c` als geprüfte Kopie: `gap` zählt zur Breite
/// des Inhalts, ein einspaltiges Raster ist so breit wie sein breitestes Kind,
/// `inline-flex` bekommt seinen Platz in der Zeile (stand immer in der ersten),
/// in `nowrap` und `pre` bricht die Zeile auch zwischen zwei Teilen nicht um.
fn layout_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/layout.c",
        "layout.c",
        &[
            // K350: Eine grosse Seite anzuordnen dauert bis 1,1 s; dazwischen
            // wirkt das Kreuz
            (
                "#include \"html/layout.h\"\n",
                "#include \"html/layout.h\"\n\nvoid ns_zwischendurch(void); /* c/spaet.c */\n",
            ),
            (
                "\t * to each in the order shown. */\n\twhile (box) {\n",
                "\t * to each in the order shown. */\n\twhile (box) {\n\t\tns_zwischendurch();\n",
            ),
            (
                "\tfor (c = inline_container->children; c; ) {\n\n",
                "\tfor (c = inline_container->children; c; ) {\n\t\tns_zwischendurch();\n\n",
            ),
            (
                "\tbool using_min_border_box = false;\n\tbool using_max_border_box = false;\n\tbool child_has_height = false;\n\n\tassert(block->type == BOX_BLOCK ||\n",
                "\tbool using_min_border_box = false;\n\tbool using_max_border_box = false;\n\tbool child_has_height = false;\n\n\tns_zwischendurch();\n\tassert(block->type == BOX_BLOCK ||\n",
            ),
            // auch `position: sticky` ist Bezug für `absolute` (rtr.ch, srf.ch)
            (
                "\t\t} else if (c->style && css_computed_position(c->style) ==\n\t\t\t\tCSS_POSITION_RELATIVE) {\n",
                "\t\t} else if (c->style && (css_computed_position(c->style) ==\n\t\t\t\tCSS_POSITION_RELATIVE ||\n\t\t\t\tcss_computed_position(c->style) == CSS_POSITION_STICKY)) {\n",
            ),
            // Bezugskasten für `position: absolute` ist auch bei Flex die Innenkante,
            // Prozentbreiten zählen von ihr aus
            (
                "/**\n * Layout and position an absolutely positioned box.\n",
                "/* ESP32-OS: Kästen, deren Innenabstand zum Bezugskasten gehört */\nstatic bool ns_bezug(const struct box *b)\n{\n\treturn b->type == BOX_BLOCK || b->type == BOX_FLEX || b->type == BOX_INLINE_FLEX || b->type == BOX_INLINE_BLOCK || b->type == BOX_TABLE_CELL;\n}\n\n/**\n * Layout and position an absolutely positioned box.\n",
            ),
            (
                "\tbox->float_container = containing_block;\n\tlayout_find_dimensions(&content->unit_len_ctx, available_width, -1,\n",
                "\tbox->float_container = containing_block;\n\tlayout_find_dimensions(&content->unit_len_ctx, containing_block->width, -1,\n",
            ),
            (
                "\tif (containing_block->type == BOX_BLOCK ||\n\t\t\tcontaining_block->type == BOX_INLINE_BLOCK ||\n\t\t\tcontaining_block->type == BOX_TABLE_CELL) {\n\t\t/* Block level container => temporarily increase",
                "\tif (ns_bezug(containing_block)) {\n\t\t/* Block level container => temporarily increase",
            ),
            (
                "\tif (containing_block->type == BOX_BLOCK ||\n\t\t\tcontaining_block->type == BOX_INLINE_BLOCK ||\n\t\t\tcontaining_block->type == BOX_TABLE_CELL) {\n\t\t/* Block-level ancestor => reset container's width */",
                "\tif (ns_bezug(containing_block)) {\n\t\t/* Block-level ancestor => reset container's width */",
            ),
            (
                "\tif (containing_block->type == BOX_BLOCK ||\n\t\t\tcontaining_block->type == BOX_INLINE_BLOCK ||\n\t\t\tcontaining_block->type == BOX_TABLE_CELL) {\n\t\t/* Block-level ancestor => reset container's height */",
                "\tif (ns_bezug(containing_block)) {\n\t\t/* Block-level ancestor => reset container's height */",
            ),
            // K262: Breite nach dem Inhalt (ns_raster.h)
            (
                "	/* set whether the minimum width is of any interest for this box */\n	if (((block->parent && lh__box_is_float_box(block->parent)) ||\n",
                "	if (ns_breite_art(block->style) != 0)\n		block->flags |= NEED_MIN;\n\n	/* set whether the minimum width is of any interest for this box */\n	if (((block->parent && lh__box_is_float_box(block->parent)) ||\n",
            ),
            (
                "	if (max < min) {\n		min = max;\n	}\n\n	calculate_mbp_width(&content->unit_len_ctx, block->style, LEFT,\n			true, false, false, &extra_fixed, &extra_frac);\n",
                "	if (max < min) {\n		min = max;\n	}\n	if (ns_breite_art(block->style) == 2)\n		min = max;\n	else if (ns_breite_art(block->style) == 3)\n		max = min;\n\n	calculate_mbp_width(&content->unit_len_ctx, block->style, LEFT,\n			true, false, false, &extra_fixed, &extra_frac);\n",
            ),
            (
                "	box->width = layout_solve_width(box, available_width, width, lm, rm,\n			max_width, min_width);\n	box->height = height;\n",
                "	if (width == AUTO && ns_breite_art(style) != 0 && box->max_width != UNKNOWN_MAX_WIDTH) {\n		const int rand = (margin[LEFT] == AUTO ? 0 : margin[LEFT]) + (margin[RIGHT] == AUTO ? 0 : margin[RIGHT]) +\n				 padding[LEFT] + padding[RIGHT] + border[LEFT].width + border[RIGHT].width;\n		width = box->max_width - rand;\n		if (ns_breite_art(style) == 1 && width > available_width - lm - rm - rand)\n			width = max(box->min_width, available_width - lm - rm) - rand;\n		width = max(width, 0);\n	}\n\n	box->width = layout_solve_width(box, available_width, width, lm, rm,\n			max_width, min_width);\n	box->height = height;\n",
            ),
            // K261: gemeinsame Grundlinie verschieden grosser Schrift (c/ecken.c)
            (
                "	/** \\todo  proper vertical alignment handling */\n	for (d = first; d != b; d = d->next) {\n",
                "	/** \\todo  proper vertical alignment handling */\n	const float ns_grund = ns_zeile_grund(first, b, first->parent->parent->style, used_height);\n	for (d = first; d != b; d = d->next) {\n",
            ),
            (
                "				d->y += 0.75 * (used_height - d->height);\n",
                "				d->y += ns_zeile_versatz(d, ns_grund, used_height);\n",
            ),
            (
                "/**\n * Position a line of boxes in inline formatting context.\n",
                "float ns_zeile_grund(const struct box *d, const struct box *ende, const css_computed_style *zeile, int hoch); /* c/ecken.c */\nint ns_zeile_versatz(const struct box *d, float grund, int hoch);\n\n/**\n * Position a line of boxes in inline formatting context.\n",
            ),
            (
                // Ein Wort, breiter als die ganze Zeile (lange Adressen in
                // Foren), schob die Seite in die Breite oder lief über das
                // Nächste. Schmale Kästen (Symbole, Versteckte) bleiben, und
                // Riesiges auch: Jede Zeile misst den ganzen Rest
                "\t\tif ((split == 0 || x1 - x0 <= x + space_before + w) &&\n\t\t\t\t!left && !right && inline_count == 1) {\n",
                "\t\tif (!no_wrap && split != 0 && split < 1000 && w > x1 - x0 && x1 - x0 >= 100 && !left && !right && inline_count == 1) {\n\
                 \t\t\tsize_t passt = 0;\n\
                 \t\t\tint breit = 0;\n\
                 \t\t\tfont_func->position(&fstyle, split_box->text, split, x1 - x0 - 8, &passt, &breit);\n\
                 \t\t\tif (passt != 0) {\n\t\t\t\tsplit = passt;\n\t\t\t\tw = breit;\n\t\t\t}\n\
                 \t\t}\n\
                 \t\tif ((split == 0 || x1 - x0 <= x + space_before + w) &&\n\t\t\t\t!left && !right && inline_count == 1) {\n",
            ),
            // `width: 590px; max-width: 100%` in einem Kasten, der sich nach
            // seinem Inhalt richtet: Er wird nicht breiter als der Platz
            (
                "\t\t\tif (val >= 0 && max > val) {\n\t\t\t\tmax = val;\n\t\t\t\tusing_max_border_box = border_box;\n\t\t\t}\n\t\t}\n",
                "\t\t\tif (val >= 0 && max > val) {\n\t\t\t\tmax = val;\n\t\t\t\tusing_max_border_box = border_box;\n\t\t\t}\n\t\t} else if (max_type == CSS_MAX_WIDTH_SET && wtype == CSS_WIDTH_SET) {\n\t\t\tmin = 0;\n\t\t}\n",
            ),
            (
                "\t\t\tlayout_compute_relative_offset(\n\t\t\t\t\tunit_len_ctx, box, &x, &y);\n\t\telse\n\t\t\tx = y = 0;\n",
                "\t\t{\n\t\t\tlayout_compute_relative_offset(\n\t\t\t\t\tunit_len_ctx, box, &x, &y);\n\t\t\tns_mittig(box, &x, &y);\n\t\t}\n\t\telse\n\t\t\tx = y = 0;\n",
            ),
            (
                "\t\t\t\t\tcx, cy, content))\n\t\t\t\treturn false;\n\t\t\tif (!layout_position_absolute(c, c, 0, 0, content))\n",
                "\t\t\t\t\tcx, cy, content))\n\t\t\t\treturn false;\n\t\t\tns_mittig(c, &c->x, &c->y);\n\t\t\tif (!layout_position_absolute(c, c, 0, 0, content))\n",
            ),
            // Ersatztext eines Bildes, oft in einem Rahmen mit `line-height: 0`:
            // Seine Zeilen lagen übereinander, eine Höhe hatte nur Fliesstext
            (
                "\t\t\tif (d->type == BOX_TEXT && d->height > used_height) {\n",
                "\t\t\tif ((d->type == BOX_TEXT || d->text) && d->height > used_height) {\n",
            ),
            (
                "\t\t\tb->height = line_height(&content->unit_len_ctx,\n\t\t\t\t\tb->style ? b->style :\n\t\t\t\t\tb->parent->parent->style);\n",
                "\t\t\tb->height = line_height(&content->unit_len_ctx,\n\t\t\t\t\tb->style ? b->style :\n\t\t\t\t\tb->parent->parent->style);\n\
                 \t\t\tif (b->height == 0 && b->text && b->length > 1 && b->style)\n\
                 \t\t\t\tb->height = FIXTOINT(css_unit_len2device_px(b->style, &content->unit_len_ctx, FLTTOFIX(1.3), CSS_UNIT_EM));\n",
            ),
            (
                "#include \"html/layout_internal.h\"\n",
                "#include \"ns_raster.h\"\n#include \"ns_layout_masse.h\"\n\n\
                 /* `translate(-50%, -50%)`: um die halbe eigene Grösse zurück; um die\n\
                 \x20* ganze (Bit 5 bis 8) nur, was frei steht. Was dabei rechts aus der Seite\n\
                 \x20* fiele, machte sie breiter und geht darum links hinaus\n\
                 \x20* (verschoben in c/css_vorbereitung.c) */\n\
                 static void ns_mittig(const struct box *b, int *x, int *y)\n\
                 {\n\
                 \tcss_color c = 0;\n\
                 \tint w = b->border[LEFT].width + b->padding[LEFT] + b->width + b->padding[RIGHT] + b->border[RIGHT].width;\n\
                 \tint h = b->border[TOP].width + b->padding[TOP] + b->height + b->padding[BOTTOM] + b->border[BOTTOM].width;\n\
                 \tuint8_t lage = css_computed_position(b->style);\n\
                 \tif (css_computed_background_attachment(b->style) == CSS_BACKGROUND_ATTACHMENT_FIXED && b->height > 0)\n\t\t*y -= h / 2;\n\
                 \tif (css_computed_outline_color(b->style, &c) != CSS_OUTLINE_COLOR_COLOR)\n\t\treturn;\n\
                 \tif (c & 8 && b->width > 0)\n\t\t*x -= w / 2;\n\
                 \tif (c >> 10 & 255)\n\t\t*x += (int)(c >> 10 & 255) - 128;\n\
                 \tif (c & 16 && b->height > 0)\n\t\t*y -= h / 2;\n\
                 \tif ((c & 0x3e0) == 0 || (lage != CSS_POSITION_ABSOLUTE && lage != CSS_POSITION_FIXED))\n\t\treturn;\n\
                 \tif (c & 0x20)\n\t\t*x -= w;\n\
                 \tif (c & 0x240) {\n\
                 \t\tconst struct box *r = b;\n\
                 \t\tint px, py;\n\
                 \t\twhile (r->parent != NULL)\n\t\t\tr = r->parent;\n\
                 \t\tbox_coords(b, &px, &py);\n\
                 \t\t*x += c & 0x200 || px + w >= r->width ? -px - 2 * w : w;\n\
                 \t}\n\
                 \tif (c & 0x80)\n\t\t*y -= h;\n\
                 \tif (c & 0x100)\n\t\t*y += lage == CSS_POSITION_FIXED ? -2 * h - *y : h;\n\
                 }\n\n\
                 /* Breite des Leerzeichens nach `b` (c/erzeugt.c), auch hinter Bild und Kasten */\n\
                 static int ns_leer(html_content *content, struct box *b)\n\
                 {\n\
                 \tplot_font_style_t f;\n\
                 \tif (b->space == UNKNOWN_WIDTH) {\n\
                 \t\tfont_plot_style_from_css(&content->unit_len_ctx, b->style, &f);\n\
                 \t\tcontent->font_func->width(&f, \" \", 1, &b->space);\n\
                 \t}\n\
                 \treturn b->space;\n\
                 }\n\n\
                 /* Bleibt der Inhalt von `block` in einer Zeile? */\n\
                 static bool ns_einzeilig(const struct box *block)\n\
                 {\n\
                 \tint w = css_computed_white_space(block->style);\n\
                 \treturn w == CSS_WHITE_SPACE_NOWRAP || w == CSS_WHITE_SPACE_PRE;\n\
                 }\n",
            ),
            // Der obere Abstand fällt nicht mit einem Kasten in einem festen
            // Menü davor zusammen (er ging sonst ganz verloren)
            (
                "\t\tif (box->type == BOX_BLOCK && !box->object && box->children &&\n\t\t\t\tbox->style &&\n\t\t\t\tcss_computed_overflow_y(box->style) ==\n\t\t\t\tCSS_OVERFLOW_VISIBLE) {\n\t\t\t/* Down into children. */\n",
                "\t\tif (box->type == BOX_BLOCK && !box->object && box->children &&\n\t\t\t\tbox->style &&\n\t\t\t\tcss_computed_position(box->style) != CSS_POSITION_ABSOLUTE &&\n\t\t\t\tcss_computed_position(box->style) != CSS_POSITION_FIXED &&\n\t\t\t\tcss_computed_overflow_y(box->style) ==\n\t\t\t\tCSS_OVERFLOW_VISIBLE) {\n\t\t\t/* Down into children. */\n",
            ),
            // `float` mit `display: flex` ist ein Flex-Kasten (Wikipedia, Lupe)
            (
                "\tif (b->type == BOX_TABLE || b->type == BOX_INLINE_FLEX) {\n",
                "\tif (b->type == BOX_TABLE || b->type == BOX_INLINE_FLEX || b->type == BOX_FLEX) {\n",
            ),
            // `aspect-ratio`, auch ohne Inhalt; ebenso `min-height`
            (
                "\t/* add margins, border, padding to min, max widths */\n\t/* Note: we don't know available width here so percentage margin\n",
                "\tif (block->children == NULL && (ns_verhaeltnis_zahl(block) > 0 ||\n\
                 \t\t\t(ns_computed_min_height(block->style, &height, &hunit) == CSS_MIN_HEIGHT_SET && hunit != CSS_UNIT_PCT && height > 0)))\n\
                 \t\tblock->flags |= MAKE_HEIGHT | HAS_HEIGHT;\n\n\
                 \t/* add margins, border, padding to min, max widths */\n\t/* Note: we don't know available width here so percentage margin\n",
            ),
            (
                "\t\tif (box->type == BOX_BLOCK && box->height == AUTO) {\n\t\t\tbox->height = 0;\n",
                "\t\tif (box->type == BOX_BLOCK && box->height == AUTO) {\n\t\t\tbox->height = 0;\n\t\t\tlayout_apply_minmax_height(&content->unit_len_ctx, box, NULL);\n",
            ),
            ("\t/* Find containing block for percentage heights */\n", "\th = ns_verhaeltnis(box, box->height);\n\tupdated = h != box->height;\n\tbox->height = h;\n\n\t/* Find containing block for percentage heights */\n"),
            ("\tfor (x = 0, b = first; x <= x1 - x0 && b != 0; b = b->next) {\n", "\tfor (x = 0, b = first; (x <= x1 - x0 || einzeilig) && b != 0; b = b->next) {\n"),
            ("\tfor (x = x_previous = 0, b = first; x <= x1 - x0 && b; b = b->next) {\n", "\teinzeilig = einzeilig && !left && !right;\n\tfor (x = x_previous = 0, b = first; (x <= x1 - x0 || einzeilig) && b; b = b->next) {\n"),
            ("\tif (x1 - x0 < x && split_box) {\n", "\tif (x1 - x0 < x && einzeilig)\n\t\tx1 = x0 + x;\n\tif (x1 - x0 < x && split_box) {\n"),
            ("\t/* pass 1: find height of line assuming sides at top of line: loop\n", "\tbool einzeilig = ns_einzeilig(first->parent->parent);\n\t/* pass 1: find height of line assuming sides at top of line: loop\n"),
            ("\t\t} else if ((d->type == BOX_INLINE) ||\n\t\t\t\td->type == BOX_INLINE_BLOCK) {\n", "\t\t} else if (d->type == BOX_INLINE || d->type == BOX_INLINE_BLOCK || d->type == BOX_INLINE_FLEX) {\n"),
            ("\t*line_min = min;\n\t*line_max = max;\n\n\tNSLOG(layout, DEBUG,  \"line_min", "\tif (no_wrap && min > 0)\n\t\tmin = max;\n\t*line_min = min;\n\t*line_max = max;\n\n\tNSLOG(layout, DEBUG,  \"line_min"),
            (
                "\tassert(box->type == BOX_BLOCK && (which == RIGHT || which == BOTTOM));\n\n\tif (box->style == NULL)\n",
                "\tassert(box->type == BOX_BLOCK && (which == RIGHT || which == BOTTOM));\n\n\
                 \t/* ESP32-OS: Der Balken liegt schmal über dem Inhalt */\n\
                 \tif (box->style == NULL || box->object == NULL)\n",
            ),
            ("\t\t\t\t\tc->padding[BOTTOM] += SCROLLBAR_WIDTH;\n", "\t\t\t\t\tc->padding[BOTTOM] += 0;\n"),
            ("\t\t\t\t\tc->padding[RIGHT] += SCROLLBAR_WIDTH;\n", "\t\t\t\t\tc->padding[RIGHT] += 0;\n"),
            ("\t\tpadding[RIGHT] += scrollbar_width_y;\n\t\tpadding[BOTTOM] += scrollbar_width_x;\n", "\t\tif (box->object != NULL) {\n\t\t\tpadding[RIGHT] += scrollbar_width_y;\n\t\t\tpadding[BOTTOM] += scrollbar_width_x;\n\t\t}\n"),
            (
                "\t\t\tmax += b->max_width;\n\n\t\t\tif (b->flags & HAS_HEIGHT)\n",
                "\t\t\tmax += b->max_width + (b->next ? ns_leer(content, b) : 0);\n\n\t\t\tif (b->flags & HAS_HEIGHT)\n",
            ),
            (
                "\t\tif (width > 0)\n\t\t\tmax += width;\n\n\t\t*line_has_height = true;\n",
                "\t\tif (width > 0)\n\t\t\tmax += width;\n\t\tif (b->next)\n\t\t\tmax += ns_leer(content, b);\n\n\t\t*line_has_height = true;\n",
            ),
            (
                "\t\t\t\t\tb->margin[RIGHT];\n\t\t\tspace_after = 0;\n\t\t\tcontinue;\n",
                "\t\t\t\t\tb->margin[RIGHT];\n\t\t\tspace_after = ns_leer(content, b);\n\t\t\tcontinue;\n",
            ),
            (
                "\t\tspace_after = 0;\n\n\t\t/* inline replaced, 10.3.2 and 10.6.2 */\n",
                "\t\tspace_after = ns_leer(content, b);\n\n\t\t/* inline replaced, 10.3.2 and 10.6.2 */\n",
            ),
            (
                "\t\t\tif (b->object || b->flags & REPLACE_DIM ||\n\t\t\t\t\tb->flags & IFRAME)\n\t\t\t\tspace_after = 0;\n\t\t\telse if (b->text || b->type == BOX_INLINE_END) {\n\t\t\t\tif (b->space == UNKNOWN_WIDTH) {\n\t\t\t\t\tfont_plot_style_from_css(\n\t\t\t\t\t\t\t&content->unit_len_ctx,\n\t\t\t\t\t\t\tb->style, &fstyle);\n\t\t\t\t\t/** \\todo handle errors */\n\t\t\t\t\tfont_func->width(&fstyle, \" \", 1,\n\t\t\t\t\t\t\t &b->space);\n\t\t\t\t}\n\t\t\t\tspace_after = b->space;\n\t\t\t} else {\n\t\t\t\tspace_after = 0;\n\t\t\t}\n",
                "\t\t\tspace_after = ns_leer(content, b);\n",
            ),
            (
                "static void\nlayout_get_object_dimensions(struct box *box,\n",
                "void layout_get_object_dimensions(struct box *box, int *width, int *height, int min_width, int max_width, int min_height, int max_height);\n\
                 void\n\
                 layout_get_object_dimensions(struct box *box,\n",
            ),
            (
                "\t\t\tmin = max = content_get_width(block->object);\n",
                "\t\t\t/* so breit, wie es seine Angaben machen; Prozente dürfen\n\
                 \t\t\t * es beliebig schmal machen */\n\
                 \t\t\tint hoehe = htype == CSS_HEIGHT_SET && hunit != CSS_UNIT_PCT ?\n\
                 \t\t\t\t\tFIXTOINT(css_unit_len2device_px(block->style, &content->unit_len_ctx, height, hunit)) : AUTO;\n\
                 \t\t\tmax = AUTO;\n\
                 \t\t\tlayout_get_object_dimensions(block, &max, &hoehe, INT_MIN, INT_MAX, INT_MIN, INT_MAX);\n\
                 \t\t\tmin = (wtype == CSS_WIDTH_SET && wunit == CSS_UNIT_PCT) || box_has_percentage_max_width(block) ? 0 : max;\n",
            ),
            (
                "\tif (block->type != BOX_TABLE_CELL && !lh__box_is_flex_item(block)) {\n",
                "\t/* Ein Kind im Flex-Kasten macht ihn so breit wie seine Angaben; selbst\n\
                 \t * darf es bis auf seinen Inhalt schrumpfen */\n\
                 \tint ns_inhalt = min;\n\
                 \tif (block->type != BOX_TABLE_CELL) {\n",
            ),
            (
                "\tif (htype == CSS_HEIGHT_SET && hunit != CSS_UNIT_PCT &&\n\t\t\theight > INTTOFIX(0)) {\n\t\tblock->flags |= MAKE_HEIGHT;\n",
                "\tif (lh__box_is_flex_item(block) && min > ns_inhalt &&\n\
                 \t    (ns_inhalt > 0 || !(block->flags & IS_REPLACED) || box_has_percentage_max_width(block))) {\n\
                 \t\tmin = ns_inhalt;\n\
                 \t\tusing_min_border_box = false;\n\
                 \t}\n\
                 \n\
                 \tif (htype == CSS_HEIGHT_SET && hunit != CSS_UNIT_PCT &&\n\
                 \t\t\theight > INTTOFIX(0)) {\n\
                 \t\tblock->flags |= MAKE_HEIGHT;\n",
            ),
            (
                "\t} else if (block->flags & REPLACE_DIM) {\n\t\treturn true;\n\t}\n",
                "\t} else if ((block->flags & REPLACE_DIM) && block->children == NULL) {\n\
                 \t\treturn true;\n\
                 \t}\n",
            ),
            (
                "\tif (block->gadget &&\n\t\t\t(block->gadget->type == GADGET_TEXTAREA ||\n",
                "\t/* Text in Knopf und Liste steht in der Mitte ihrer Höhe */\n\
                 \tif (block->gadget && block->height > cy - block->padding[TOP] &&\n\
                 \t    (block->gadget->type == GADGET_SUBMIT || block->gadget->type == GADGET_RESET ||\n\
                 \t     block->gadget->type == GADGET_BUTTON || block->gadget->type == GADGET_SELECT)) {\n\
                 \t\tfor (box = block->children; box != NULL; box = box->next)\n\
                 \t\t\tbox->y += (block->height - cy + block->padding[TOP]) / 2;\n\
                 \t}\n\
                 \n\
                 \tif (block->gadget &&\n\
                 \t\t\t(block->gadget->type == GADGET_TEXTAREA ||\n",
            ),
            (
                "\tlayout_minmax_block(doc, font_func, content);\n\n\tlayout_block_find_dimensions(&content->unit_len_ctx,\n",
                "\tns_flex_neuer_gang();\n\
                 \tlayout_minmax_block(doc, font_func, content);\n\
                 \n\
                 \tlayout_block_find_dimensions(&content->unit_len_ctx,\n",
            ),
            (
                // sonst fielen die Abstände nach einem Flex-Kasten durch ihn
                // hindurch und fehlten ganz
                "\t\t\t\tif (child->flags & HAS_HEIGHT)\n\t\t\t\t\tchild_has_height = true;\n",
                "\t\t\t\tif (child->flags & HAS_HEIGHT)\n\t\t\t\t\tchild_has_height = true;\n\
                 \t\t\t\tif (child->type == BOX_FLEX)\n\t\t\t\t\tchild->flags |= MAKE_HEIGHT;\n",
            ),
            (
                "\t\t\tif (lh__box_is_flex_container(block) &&\n\t\t\t    lh__flex_main_is_horizontal(block)) {\n\t\t\t\tif (block->style != NULL &&\n\t\t\t\t    css_computed_flex_wrap(block->style) ==\n\t\t\t\t\t\tCSS_FLEX_WRAP_NOWRAP) {\n\t\t\t\t\tmin += child->min_width;\n",
                "\t\t\tif (ns_nebeneinander(block)) {\n\
                 \t\t\t\tint luecke = max > 0 ? ns_abstand(block, &content->unit_len_ctx, false) : 0;\n\
                 \t\t\t\tmax += luecke;\n\
                 \t\t\t\tif (css_computed_flex_wrap(block->style) == CSS_FLEX_WRAP_NOWRAP && !ns_ist_raster(block)) {\n\
                 \t\t\t\t\tmin += child->min_width + luecke;\n",
            ),
        ],
    )
}

/// `content/handlers/html/form.c` als geprüfte Kopie (B7): Auswahl in der
/// Liste eines select per Tippen → „input“ und „change“ (c/formular.c).
fn form_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/form.c",
        "form.c",
        &[
            (
                "static void form_select_menu_clicked(struct form_control *control, int x, int y)\n{\n",
                "/* ESP32-OS (B7): Formular-Ereignisse für Skripte (c/formular.c) */\n\
                 void ns_bedienung_gewechselt(dom_node *n);\n\
                 \n\
                 static void form_select_menu_clicked(struct form_control *control, int x, int y)\n{\n",
            ),
            (
                "\tif (option != NULL) {\n\t\tform__select_process_selection(html, control, i);\n\t}\n",
                "\tif (option != NULL) {\n\
                 \t\t/* ESP32-OS (B7): Ereignisse nur bei geänderter Auswahl */\n\
                 \t\tbool gleich = !control->data.select.multiple && option->selected;\n\
                 \t\tform__select_process_selection(html, control, i);\n\
                 \t\tif (!gleich)\n\
                 \t\t\tns_bedienung_gewechselt(control->node);\n\
                 \t}\n",
            ),
            // Optionsfelder ohne Namen (jedes für sich) und ausserhalb
            // eines Formulars (vorher nicht zu wählen)
            (
                "void form_radio_set(struct form_control *radio)\n{\n",
                "void ns_optionsfeld_allein(struct form_control *radio); /* c/neu_layout.c */\n\n\
                 void form_radio_set(struct form_control *radio)\n{\n",
            ),
            (
                "\tif (!radio->form)\n\t\treturn;\n\n\tif (radio->selected)\n\t\treturn;\n\n\tfor (control = radio->form->controls; control;\n",
                "\tif (radio->selected)\n\t\treturn;\n\n\tif (!radio->form)\n\t\tns_optionsfeld_allein(radio);\n\n\
                 \tfor (control = radio->form ? radio->form->controls : NULL; control;\n",
            ),
            (
                "\t\tif (strcmp(control->name, radio->name) != 0)\n\t\t\tcontinue;\n\n\t\tif (control->selected) {\n",
                "\t\tif (control->name == NULL || radio->name == NULL || strcmp(control->name, radio->name) != 0)\n\t\t\tcontinue;\n\n\t\tif (control->selected) {\n",
            ),
            // Zeilen so hoch wie ein Knopf (34 × 1,2 = 40), der Text in ihrer
            // Mitte
            ("struct form_select_menu {\n", "struct form_select_menu {\n\tint ns_schrift; /* Zeilenhöhe der Schrift allein */\n"),
            (
                "\t\tline_height_with_spacing = menu->line_height +\n",
                "\t\tmenu->ns_schrift = menu->line_height;\n\t\tif (menu->line_height < 34)\n\t\t\tmenu->line_height = 34;\n\n\t\tline_height_with_spacing = menu->line_height +\n",
            ),
            ("\t\t\t(int) (line_height * (0.75 + SELECT_LINE_SPACING));\n", "\t\t\t(int) (line_height_with_spacing / 2 + menu->ns_schrift * scale * 0.35);\n"),
            // … und beim Wischen über der offenen Liste
            (
                "/* private interface described in html/form_internal.h */\nvoid\nform_select_mouse_drag_end(struct form_control *control,\n",
                "bool ns_auswahl_rollen(struct form_control *control, int x, int y, int scry);\n\
                 bool ns_auswahl_rollen(struct form_control *control, int x, int y, int scry)\n{\n\
                 \tstruct form_select_menu *menu = control->data.select.menu;\n\
                 \tstruct box *box = control->box;\n\tint bx, by;\n\
                 \tbox_coords(box, &bx, &by);\n\
                 \tbx -= box->border[LEFT].width;\n\
                 \tby += box->height + box->border[BOTTOM].width + box->padding[BOTTOM] + box->padding[TOP];\n\
                 \tif (x < bx || x >= bx + menu->width || y < by || y >= by + menu->height)\n\t\treturn false;\n\
                 \tscrollbar_scroll(menu->scrollbar, scry);\n\treturn true;\n}\n\n\
                 void\nform_select_mouse_drag_end(struct form_control *control,\n",
            ),
        ],
    )
}

/// `content/handlers/html/interaction.c` als geprüfte Kopie (B7): bricht
/// ein Skript den Klick ab (preventDefault), folgt NetSurf weder Link noch
/// Absendeknopf und nimmt das Umschalten eines Kästchens zurück, sonst
/// „input“/„change“ an ein umgeschaltetes Kästchen oder Optionsfeld; vor
/// dem Abschicken über einen Knopf „submit“ ans Formular (c/formular.c).
fn interaction_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/html/interaction.c",
        "interaction.c",
        &[
            (
                "#include \"html/interaction.h\"\n",
                "#include \"html/interaction.h\"\n#include \"ns_erzeugt.h\"\n\n\
                 /* ESP32-OS (B7): Formular-Ereignisse für Skripte (c/formular.c) */\n\
                 bool ns_ereignis_frei(dom_string *typ, dom_node *ziel, bool sprudelt, bool abbrechbar);\n\
                 bool ns_formular_absenden_erlaubt(struct form *form);\n\
                 void ns_formular_zuruecksetzen(struct form *form);\n\
                 bool ns_verdeckt(const struct box *b, const struct box *oben); /* c/raster.c */\n\
                 /* Kästchen/Optionsfeld beim letzten Klick umgeschaltet */\n\
                 static bool ns_umgeschaltet;\n\
                 /* Teil eines Wortes (Umlaute sind Bytes ab 0x80) */\n\
                 static bool ns_im_wort(unsigned char c)\n{\n\
                 \treturn c >= 0x80 || c == '-' || c == '_' || (c >= '0' && c <= '9') || ((c | 0x20) >= 'a' && (c | 0x20) <= 'z');\n}\n",
            ),
            // `z-index` und `pointer-events: none`: der Tipp gilt dem, was oben liegt
            ("\tint box_y = 0;\n\n\t/* initialise the mouse action state data */\n", "\tint box_y = 0;\n\tconst struct box *ns_oben = html->layout;\n\n\t/* initialise the mouse action state data */\n"),
            (
                "\t\tif (box->node != NULL) {\n\t\t\tman->node = box->node;\n\t\t}\n",
                "\t\tif (ns_verdeckt(box, ns_oben))\n\t\t\tgoto next_box;\n\t\tns_oben = box;\n\n\t\tif (box->node != NULL) {\n\t\t\tman->node = box->node;\n\t\t}\n",
            ),
            // der schmale Balken fängt dem Verweis darunter keinen Tipp ab
            ("\t\t\t\tif ((box->scroll_y != NULL) &&\n", "\t\t\t\tif (box->object != NULL && (box->scroll_y != NULL) &&\n"),
            ("\t\t\t\t} else if ((box->scroll_x != NULL) &&\n", "\t\t\t\t} else if (box->object != NULL && (box->scroll_x != NULL) &&\n"),
            (
                "\t\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\t\t\tmas->gadget.control->selected = !mas->gadget.control->selected;\n",
                "\t\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\t\t\tns_umgeschaltet = true;\n\t\t\tmas->gadget.control->selected = !mas->gadget.control->selected;\n",
            ),
            (
                "\t\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\t\t\tform_radio_set(mas->gadget.control);\n",
                "\t\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\t\t\tns_umgeschaltet = !mas->gadget.control->selected;\n\t\t\tform_radio_set(mas->gadget.control);\n",
            ),
            (
                "\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\t\tfire_generic_dom_event(corestring_dom_click, mas.node, true, true);\n\t}\n",
                "\tif (mouse & BROWSER_MOUSE_CLICK_1) {\n\
                 \t\t/* ESP32-OS (B7): abgebrochener Klick – keine Folgeaktion */\n\
                 \t\tif (!ns_ereignis_frei(corestring_dom_click, mas.node, true, true)) {\n\
                 \t\t\tif (mas.gadget.control != NULL && mas.gadget.control->type == GADGET_CHECKBOX) {\n\
                 \t\t\t\tmas.gadget.control->selected = !mas.gadget.control->selected;\n\
                 \t\t\t\tdom_html_input_element_set_checked(\n\
                 \t\t\t\t\t(dom_html_input_element *)(mas.gadget.control->node),\n\
                 \t\t\t\t\tmas.gadget.control->selected);\n\
                 \t\t\t\thtml__redraw_a_box(html, mas.gadget.box);\n\
                 \t\t\t}\n\
                 \t\t\tmas.result.action = ACTION_NONE;\n\
                 \t\t} else if (mas.gadget.control == NULL && mas.link.url == NULL) {\n\
                 \t\t\tns_klappen(html, mas.node);\n\
                 \t\t} else if (ns_umgeschaltet && mas.gadget.control != NULL) {\n\
                 \t\t\tns_umgestellt(html, mas.gadget.control->node);\n\
                 \t\t} else if (mas.gadget.control != NULL && mas.gadget.control->type == GADGET_RESET) {\n\
                 \t\t\tns_formular_zuruecksetzen(mas.gadget.control->form);\n\
                 \t\t}\n\
                 \t\tns_umgeschaltet = false;\n\
                 \t}\n",
            ),
            (
                // Länger halten (rechte Taste) markiert das Wort unter dem
                // Finger; upstream verschob es die nächste Grenze der Auswahl
                "\t\t\tif (selection_click(html->sel,\n",
                "\t\t\tif (mouse & BROWSER_MOUSE_CLICK_2) {\n\
                 \t\t\t\tconst char *t = mas->text.box->text;\n\
                 \t\t\t\tsize_t von = idx, bis = idx;\n\
                 \t\t\t\twhile (von > 0 && ns_im_wort(t[von - 1]))\n\t\t\t\t\tvon--;\n\
                 \t\t\t\twhile (bis < mas->text.box->length && ns_im_wort(t[bis]))\n\t\t\t\t\tbis++;\n\
                 \t\t\t\tselection_clear(html->sel, true);\n\
                 \t\t\t\tif (von < bis)\n\
                 \t\t\t\t\tselection_set_position(html->sel, mas->text.box->byte_offset + von, mas->text.box->byte_offset + bis);\n\
                 \t\t\t\tdone = true;\n\
                 \t\t\t} else if (selection_click(html->sel,\n",
            ),
            (
                "\tcase ACTION_SUBMIT:\n\t\tres = form_submit(content_get_url(c),\n",
                "\tcase ACTION_SUBMIT:\n\
                 \t\t/* ESP32-OS (B7): „submit“ ans Formular, abbrechbar */\n\
                 \t\tif (!ns_formular_absenden_erlaubt(mas.gadget.control->form))\n\
                 \t\t\tbreak;\n\
                 \t\tres = form_submit(content_get_url(c),\n",
            ),
        ],
    )
}

/// `libdom/src/html/html_text_area_element.c` als geprüfte Kopie (B7):
/// value ist vom Inhalt getrennt wie im Standard (upstream überschrieb
/// `set_value` den Inhalt – der ist aber die Vorgabe, defaultValue/reset();
/// NetSurf liest den Wert nur über `get_value`), und `get_value` gibt den
/// vorigen Text frei, solange der Wert noch dem Inhalt folgt.
/// libdom `html_document.c` als geprüfte Kopie (BR2): Schlägt beim Anlegen
/// eines Dokuments schon `memoised` fehl (Heap voll), räumte der Fehlerweg
/// `doc->elements` auf, bevor es gesetzt war – das Dokument stammt aus
/// malloc, der Zeiger war Müll (am Board: Absturz in
/// `_dom_html_document_initialise`, Zeiger zeigte auf Text).
fn dom_dokument_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "../libdom/src/html/html_document.c",
        "dom_html_document.c",
        &[
            (
                "\tdoc->body = NULL;\n\n\tdoc->memoised = calloc(",
                "\tdoc->body = NULL;\n\t/* ESP32-OS (BR2): vor dem ersten goto out gesetzt */\n\tdoc->memoised = NULL;\n\tdoc->elements = NULL;\n\n\tdoc->memoised = calloc(",
            ),
            ("#include <stdlib.h>\n", "#include <stdlib.h>\n#include <string.h>\n"),
            (
                "/* Initialise a HTMLDocument */\ndom_exception _dom_html_document_initialise(",
                "/* ESP32-OS: Worte, die mit je einer Null hintereinander stehen, der Reihe nach\n * anlegen (je Wort eigene Befehle waren zusammen 9 KB) */\nstatic dom_exception worte_anlegen(const char *w, size_t n, dom_string **ziel)\n{\n\tconst char *ende = w + n;\n\n\twhile (w < ende) {\n\t\tsize_t l = strlen(w);\n\t\tdom_exception e = dom_string_create_interned((const uint8_t *) w, l, ziel++);\n\t\tif (e != DOM_NO_ERR)\n\t\t\treturn e;\n\t\tw += l + 1;\n\t}\n\treturn DOM_NO_ERR;\n}\n\n/* Initialise a HTMLDocument */\ndom_exception _dom_html_document_initialise(",
            ),
            (
                "#define HTML_DOCUMENT_STRINGS_ACTION(attr,str)\t\t\t\t\\\n\terror = dom_string_create_interned((const uint8_t *) #str,\t\\\n\t\t\tSLEN(#str), &doc->memoised[hds_##attr]);\t\\\n\tif (error != DOM_NO_ERR) {\t\t\t\t\t\\\n\t\tgoto out;\t\t\t\t\t\t\\\n\t}\n\n#include \"html_document_strings.h\"\n",
                "\tstatic const char merkworte[] =\n#define HTML_DOCUMENT_STRINGS_ACTION(attr,str) #str \"\\0\"\n#include \"html/html_document_strings.h\"\n\t;\n\terror = worte_anlegen(merkworte, sizeof(merkworte) - 1, doc->memoised);\n\tif (error != DOM_NO_ERR)\n\t\tgoto out;\n",
            ),
            (
                "#define DOM_HTML_ELEMENT_STRINGS_ENTRY(tag)\t\t\t\t\\\n\terror = dom_string_create_interned((const uint8_t *) #tag,\t\\\n\t\t\tSLEN(#tag),\t\t\t\t\t\\\n\t\t\t&doc->elements[DOM_HTML_ELEMENT_TYPE_##tag]);\t\\\n\tif (error != DOM_NO_ERR) {\t\t\t\t\t\\\n\t\tgoto out;\t\t\t\t\t\t\\\n\t}\n\n#include <dom/html/html_elements.h>\n",
                "\tstatic const char elementworte[] =\n#define DOM_HTML_ELEMENT_STRINGS_ENTRY(tag) #tag \"\\0\"\n#include <dom/html/html_elements.h>\n\t;\n\terror = worte_anlegen(elementworte, sizeof(elementworte) - 1, doc->elements);\n\tif (error != DOM_NO_ERR)\n\t\tgoto out;\n",
            ),
        ],
    )
}

/// `libnsfb/src/plot/generic.c` ohne die Farbformate, die hier niemand benutzt.
fn zeichner_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "../libnsfb/src/plot/generic.c",
        "nsfb_generic.c",
        &[
            ("extern const nsfb_plotter_fns_t _nsfb_8bpp_plotters;\n", ""),
            ("extern const nsfb_plotter_fns_t _nsfb_32bpp_xrgb8888_plotters;\n", ""),
            ("\t\ttable = &_nsfb_32bpp_xrgb8888_plotters;\n\t\tnsfb->bpp = 32;\n\t\tbreak;\n", "\t\treturn false;\n"),
            ("\t\ttable = &_nsfb_8bpp_plotters;\n\t\tnsfb->bpp = 8;\n\t\tbreak;\n", "\t\treturn false;\n"),
        ],
    )
}

/// `utils/corestrings.c`: Die 320 festen Worte des Browsers, jedes mit eigenen
/// Befehlen zum Anlegen und Freigeben (20 KB). Stattdessen eine Tabelle aus
/// `corestringlist.h` und je eine Schleife.
fn kernworte_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let q = &q.join("netsurf");
    let liste = q.join("utils/corestringlist.h");
    println!("cargo:rerun-if-changed={}", liste.display());
    let t = std::fs::read_to_string(&liste).expect("corestringlist.h");
    let mut worte = [(); 3].map(|()| Vec::new());
    for z in t.lines().map(str::trim).filter(|z| z.starts_with("CORESTRING_")) {
        let (macht, rest) = z.split_once('(').expect("Zeile der Liste");
        let innen = rest.strip_suffix(");").expect("Zeile der Liste");
        let (art, name) = match macht {
            "CORESTRING_LWC_STRING" | "CORESTRING_LWC_VALUE" => (0, "lwc"),
            "CORESTRING_DOM_STRING" | "CORESTRING_DOM_VALUE" => (1, "dom"),
            "CORESTRING_NSURL" => (2, "nsurl"),
            _ => panic!("corestringlist.h: {z}"),
        };
        let (n, wert) = innen.split_once(',').map_or_else(|| (innen, format!("\"{innen}\"")), |(n, w)| (n, w.trim().to_string()));
        worte[art].push(format!("\t{{ &corestring_{name}_{n}, {wert} }},\n"));
    }
    let anzahl = worte.each_ref().map(Vec::len);
    assert!(anzahl.iter().sum::<usize>() > 300, "corestringlist.h: {anzahl:?}");
    let tabelle: String = worte.into_iter().flatten().collect();
    let datei = ziel.join("corestrings.c");
    let quelle = std::fs::read_to_string(q.join("utils/corestrings.c")).expect("corestrings.c").replace("\r\n", "\n");
    let (kopf, _) = quelle.split_once("/* exported interface documented in utils/corestrings.h */").expect("corestrings.c");
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (kernworte_kopie) aus utils/corestrings.c. */\n{kopf}{}", KERNWORTE.replace("@WORTE@", &tabelle).replace("@LWC@", &anzahl[0].to_string()).replace("@DOM@", &(anzahl[0] + anzahl[1]).to_string()));
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("corestrings.c");
    }
    datei
}

const KERNWORTE: &str = r#"/* wohin, was; erst lwc_string, dann dom_string, dann nsurl */
static const struct {
	void *ziel;
	const char *wort;
} worte[] = {
@WORTE@};

#define ALLE ((int)(sizeof(worte) / sizeof(worte[0])))

nserror corestrings_fini(void)
{
	int i;

	for (i = 0; i < ALLE; i++) {
		if (i < @LWC@) {
			lwc_string **z = worte[i].ziel;
			if (*z != NULL)
				lwc_string_unref(*z);
			*z = NULL;
		} else if (i < @DOM@) {
			dom_string **z = worte[i].ziel;
			if (*z != NULL)
				dom_string_unref(*z);
			*z = NULL;
		} else {
			nsurl **z = worte[i].ziel;
			if (*z != NULL)
				nsurl_unref(*z);
			*z = NULL;
		}
	}
	return NSERROR_OK;
}

nserror corestrings_init(void)
{
	nserror error = NSERROR_OK;
	int i;

	for (i = 0; i < ALLE && error == NSERROR_OK; i++) {
		const char *w = worte[i].wort;
		size_t n = strlen(w);

		if (i < @LWC@) {
			lwc_string **z = worte[i].ziel;
			if (lwc_intern_string(w, n, z) != lwc_error_ok || *z == NULL)
				error = NSERROR_NOMEM;
		} else if (i < @DOM@) {
			dom_string **z = worte[i].ziel;
			if (dom_string_create_interned((const uint8_t *)w, n, z) != DOM_NO_ERR || *z == NULL)
				error = NSERROR_NOMEM;
		} else {
			error = nsurl_create(w, (nsurl **)worte[i].ziel);
		}
	}
	if (error != NSERROR_OK)
		corestrings_fini();
	return error;
}
"#;

/// `bindings/hubbub/parser.c` als geprüfte Kopie: Der Parser liefert Text an
/// jedem `&uuml;` geteilt. NetSurf bricht Zeilen zwischen zwei Textknoten um,
/// auch mitten im Wort; darum kommt der Teil zum Text davor.
fn dom_parser_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "../libdom/bindings/hubbub/parser.c",
        "dom_hubbub_parser.c",
        &[
            ("#include \"parser.h\"\n#include \"utils.h\"\n", "#include \"bindings/hubbub/parser.h\"\n#include \"bindings/hubbub/utils.h\"\n"),
            (
                "\t/* By now, we MUST have constructed an element */\n",
                "\tns_elemente++;\n\
                 \tns_fotos += tag->name.len == 7 && memcmp(tag->name.ptr, \"picture\", 7) == 0;\n\
                 \t/* By now, we MUST have constructed an element */\n",
            ),
            (
                "\tvoid *mctx;\t\t/**< Pointer to client data */\n};\n\n/* Forward",
                "\tvoid *mctx;\t\t/**< Pointer to client data */\n\tbool ns_sparsam; /* ohne JavaScript: ns_unnoetig() */\n};\n\nunsigned ns_elemente, ns_fotos; /* bisher angelegt (c/abruf.c) */\n\n/* Forward",
            ),
            (
                "\tbinding->doc = NULL;\n\tbinding->encoding = params->enc;\n",
                "\tbinding->doc = NULL;\n\tbinding->ns_sparsam = !params->enable_script;\n\tbinding->encoding = params->enc;\n",
            ),
            (
                "\tbinding->doc = (struct dom_document *)dom_node_ref(document);\n",
                "\tbinding->doc = (struct dom_document *)dom_node_ref(document);\n\tbinding->ns_sparsam = !params->enable_script;\n",
            ),
            (
                "static hubbub_error add_attributes(void *parser, void *node,\n\
                 \t\tconst hubbub_attribute *attributes, uint32_t n_attributes)\n\
                 {\n\
                 \tdom_hubbub_parser *dom_parser = (dom_hubbub_parser *) parser;\n\
                 \tdom_exception err;\n\
                 \tuint32_t i;\n\
                 \n\
                 \tfor (i = 0; i < n_attributes; i++) {\n\
                 \t\tdom_string *name, *value;\n\
                 \n\
                 ",
                "/* ESP32-OS: Lädt die Seite ohne JavaScript, fragt nach manchem Attribut\n\
                 \x20* niemand mehr. Jedes braucht Platz im Baum, und bei Wikipedia ist es fast die\n\
                 \x20* Hälfte (29 000 bei „Schweiz“): JSON und lange Werte in `data-…`, `on…`, RDFa, die Nummern\n\
                 \x20* jedes Elements (`id=\"mwAb\"`) und der Titel eines Verweises (steht in der\n\
                 \x20* Adresse, zu sehen nur mit einer Maus). */\n\
                 static bool ns_koerper(void *node)\n\
                 {\n\
                 \tdom_string *n = NULL;\n\
                 \tconst bool ja = dom_node_get_node_name((struct dom_node *)node, &n) == DOM_NO_ERR && n != NULL && strcasecmp(dom_string_data(n), \"body\") == 0;\n\
                 \tif (n != NULL)\n\
                 \t\tdom_string_unref(n);\n\
                 \treturn ja;\n\
                 }\n\
                 static bool ns_unnoetig(const hubbub_attribute *a, bool verweis, void *node)\n\
                 {\n\
                 \tconst char *n = (const char *)a->name.ptr, *w = (const char *)a->value.ptr;\n\
                 \tconst size_t m = a->name.len, l = a->value.len;\n\
                 \t/* Was erst ein Skript aufdeckt, bliebe für immer verborgen: ein Platzhalter\n\
                 \x20\t * statt des Titels (css.ch, postfinance.ch) */\n\
                 \tif (m == 5 && memcmp(n, \"class\", 5) == 0) {\n\
                 \t\tstatic const char *const W[] = { \"skeleton-active\", \"is-loading\", \"invisible\" };\n\
                 \t\tfor (size_t k = 0; k < 3; k++) {\n\
                 \t\t\tconst size_t z = strlen(W[k]);\n\
                 \t\t\tfor (size_t i = 0; i + z <= l; i++)\n\
                 \t\t\t\tif (w[i] == W[k][0] && memcmp(w + i, W[k], z) == 0 && (i == 0 || w[i - 1] == ' ') && (i + z == l || w[i + z] == ' ') && (k < 2 || ns_koerper(node)))\n\
                 \t\t\t\t\tmemset((char *)w + i, ' ', z);\n\
                 \t\t}\n\
                 \t}\n\
                 \tif (m == 5 && memcmp(n, \"style\", 5) == 0 && l > 16 && l < 20 && memcmp(w, \"visibility:\", 11) == 0)\n\
                 \t\treturn memcmp(w + 11 + (w[11] == ' '), \"hidden\", 6) == 0;\n\
                 \tif (m == 7 && memcmp(n, \"v-cloak\", 7) == 0)\n\
                 \t\treturn true;\n\
                 \tif (m > 5 && memcmp(n, \"data-\", 5) == 0 && (m < 8 || memcmp(n, \"data-src\", 8) != 0))\n\
                 \t\treturn l > 40 || (l > 0 && (w[0] == '{' || w[0] == '['));\n\
                 \tif (m == 2 && memcmp(n, \"id\", 2) == 0)\n\
                 \t\treturn l > 2 && l < 7 && memcmp(w, \"mw\", 2) == 0 && w[2] >= 'A' && w[2] <= 'Z';\n\
                 \tif (m == 3 && memcmp(n, \"rel\", 3) == 0)\n\
                 \t\treturn l == 11 && memcmp(w, \"mw:WikiLink\", 11) == 0;\n\
                 \tif (m == 5 && memcmp(n, \"title\", 5) == 0)\n\
                 \t\treturn verweis;\n\
                 \treturn (m > 4 && n[0] == 'o' && n[1] == 'n') || (m == 5 && memcmp(n, \"about\", 5) == 0) ||\n\
                 \t       (m == 8 && (memcmp(n, \"resource\", 8) == 0 || memcmp(n, \"property\", 8) == 0 || memcmp(n, \"itemprop\", 8) == 0));\n\
                 }\n\
                 \n\
                 static hubbub_error add_attributes(void *parser, void *node,\n\
                 \t\tconst hubbub_attribute *attributes, uint32_t n_attributes)\n\
                 {\n\
                 \tdom_hubbub_parser *dom_parser = (dom_hubbub_parser *) parser;\n\
                 \tdom_exception err;\n\
                 \tuint32_t i;\n\
                 \tbool verweis = false;\n\
                 \n\
                 \tfor (i = 0; i < n_attributes; i++)\n\
                 \t\tverweis |= attributes[i].name.len == 4 && memcmp(attributes[i].name.ptr, \"href\", 4) == 0;\n\
                 \tfor (i = 0; i < n_attributes; i++) {\n\
                 \t\tdom_string *name, *value;\n\
                 \n\
                 \t\tif (dom_parser->ns_sparsam && ns_unnoetig(&attributes[i], verweis, node))\n\
                 \t\t\tcontinue;\n\
                 ",
            ),
            (
                "static hubbub_error append_child(void *parser, void *parent, void *child,\n\t\tvoid **result)\n{\n\tdom_hubbub_parser *dom_parser = (dom_hubbub_parser *) parser;\n\tdom_exception err;\n\n",
                "/* ESP32-OS: Text an den Text davor hängen (kurz genug, dass viele Teile\n\
                 \x20* nicht quadratisch kosten) */\n\
                 static bool text_anhaengen(struct dom_node *parent, struct dom_node *child, void **result)\n\
                 {\n\
                 \tdom_node_type art = DOM_NODE_TYPE_COUNT;\n\
                 \tstruct dom_node *davor = NULL;\n\
                 \tdom_string *alt = NULL, *neu = NULL;\n\
                 \tbool gut = false;\n\
                 \tif (dom_node_get_node_type(child, &art) != DOM_NO_ERR || art != DOM_TEXT_NODE ||\n\
                 \t    dom_node_get_last_child(parent, &davor) != DOM_NO_ERR || davor == NULL)\n\
                 \t\treturn false;\n\
                 \tif (davor != child && dom_node_get_node_type(davor, &art) == DOM_NO_ERR && art == DOM_TEXT_NODE &&\n\
                 \t    dom_characterdata_get_data((dom_characterdata *)davor, &alt) == DOM_NO_ERR && alt != NULL &&\n\
                 \t    dom_string_byte_length(alt) < 2048 &&\n\
                 \t    dom_characterdata_get_data((dom_characterdata *)child, &neu) == DOM_NO_ERR && neu != NULL)\n\
                 \t\tgut = dom_characterdata_append_data((dom_characterdata *)davor, neu) == DOM_NO_ERR;\n\
                 \tif (alt != NULL)\n\
                 \t\tdom_string_unref(alt);\n\
                 \tif (neu != NULL)\n\
                 \t\tdom_string_unref(neu);\n\
                 \tif (gut)\n\
                 \t\t*result = davor;\n\
                 \telse\n\
                 \t\tdom_node_unref(davor);\n\
                 \treturn gut;\n\
                 }\n\
                 \n\
                 static hubbub_error append_child(void *parser, void *parent, void *child,\n\
                 \t\tvoid **result)\n\
                 {\n\
                 \tdom_hubbub_parser *dom_parser = (dom_hubbub_parser *) parser;\n\
                 \tdom_exception err;\n\
                 \tdom_node_type art;\n\
                 \n\
                 \t/* (ohne JavaScript fragt niemand nach Kommentaren, chefkoch.de hat 1800) */\n\
                 \tif (dom_parser->ns_sparsam && dom_node_get_node_type((struct dom_node *) child, &art) == DOM_NO_ERR && art == DOM_COMMENT_NODE) {\n\
                 \t\t*result = dom_node_ref((struct dom_node *) child);\n\
                 \t\treturn HUBBUB_OK;\n\
                 \t}\n\
                 \tif (text_anhaengen(parent, child, result))\n\
                 \t\treturn HUBBUB_OK;\n\
                 \n",
            ),
        ],
    )
}

/// libdom `core/node.c` als geprüfte Kopie: der Text eines Elements in einem Zug
fn dom_knoten_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("libdom/src/core/node.c");
    let t = std::fs::read_to_string(&quelle).expect("libdom node.c").replace("\r\n", "\n");
    let anfang = t.find("dom_exception _dom_node_get_text_content(dom_node_internal *node,").expect("_dom_node_get_text_content");
    let ende = anfang + t[anfang..].find("\n}\n").expect("Ende von _dom_node_get_text_content") + 3;
    let alt = t[anfang..ende].to_string();
    kopie_mit(q, ziel, "../libdom/src/core/node.c", "dom_core_node.c", &[(
        &alt,
        r"static const dom_node_internal *ns_danach(const dom_node_internal *n, const dom_node_internal *wurzel)
{
	if (n->first_child != NULL)
		return n->first_child;
	while (n != wurzel && n->next == NULL)
		n = n->parent;
	return n == wurzel ? NULL : n->next;
}

/* ESP32-OS: in einem Zug statt Stück für Stück. Ein <style> mit 300 KB liegt in
 * rund 150 Stücken im Baum, und jedes kopierte alles davor noch einmal. */
dom_exception _dom_node_get_text_content(dom_node_internal *node, dom_string **result)
{
	const dom_node_internal *n;
	dom_string *einzig = NULL;
	size_t laenge = 0;
	unsigned teile = 0;
	uint8_t *text = NULL;
	dom_exception err;

	*result = NULL;
	do {
		if (teile > 0 && (text = malloc(laenge + 1)) == NULL)
			return DOM_NO_MEM_ERR;
		laenge = 0;
		for (n = ns_danach(node, node); n != NULL; n = ns_danach(n, node)) {
			if ((n->type != DOM_TEXT_NODE && n->type != DOM_CDATA_SECTION_NODE) || n->value == NULL)
				continue;
			if (text != NULL)
				memcpy(text + laenge, dom_string_data(n->value), dom_string_byte_length(n->value));
			else
				teile++;
			laenge += dom_string_byte_length(n->value);
			einzig = n->value;
		}
		if (teile == 0)
			return DOM_NO_ERR;
		if (teile == 1) {
			*result = dom_string_ref(einzig);
			return DOM_NO_ERR;
		}
	} while (text == NULL);
	err = dom_string_create(text, laenge, result);
	free(text);
	return err;
}
",
    )])
}

/// libdom `core/element.c` als geprüfte Kopie (Y3): Ändert ein Skript ein
/// schon vorhandenes `class`-Attribut (className = …, classList.remove),
/// blieb die zwischengespeicherte Klassenliste die alte – libcss wählte
/// beim Neu-Layout weiter nach den alten Klassen (PC-Test 13.12.: Klasse
/// entfernt, Farbe blieb). Upstream baut die Liste nur beim Anlegen des
/// Attributs. Dazu entfallen die vier Ereignisse je Attribut, solange ein
/// Element noch nirgends hängt und niemand zuhört.
fn dom_element_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "../libdom/src/core/element.c",
        "dom_core_element.c",
        &[
            // Voller Speicher: Der Listeneintrag hält Name und Namensraum noch nicht
            (
                "\t\tif (DOM_NO_ERR != _dom_attr_get_value(attr, &value)) {\n\t\t\t_dom_element_attr_list_node_destroy(new_list_node);\n",
                "\t\tif (DOM_NO_ERR != _dom_attr_get_value(attr, &value)) {\n\t\t\tfree(new_list_node);\n",
            ),
            (
                "\t\t\t_dom_element_attr_list_node_destroy(new_list_node);\n\t\t\tdom_string_unref(value);\n",
                "\t\t\tfree(new_list_node);\n\t\t\tdom_string_unref(value);\n",
            ),
            // Voller Speicher: die gescheiterte Klasse zählt nicht mit
            (
                "\t\t\t\tif (lwc_intern_string(s, pos - s, \n\t\t\t\t\t\t&classes[n_classes++]) !=\n\t\t\t\t\t\tlwc_error_ok)\n\t\t\t\t\tgoto error;\n",
                "\t\t\t\tif (lwc_intern_string(s, pos - s, \n\t\t\t\t\t\t&classes[n_classes]) !=\n\t\t\t\t\t\tlwc_error_ok)\n\t\t\t\t\tgoto error;\n\t\t\t\tn_classes++;\n",
            ),
            (
            "\t\terr = dom_attr_set_value(match->attr, value);\n\t\tif (err != DOM_NO_ERR)\n\t\t\treturn err;\n",
            "\t\terr = dom_attr_set_value(match->attr, value);\n\t\tif (err != DOM_NO_ERR)\n\t\t\treturn err;\n\n\
             \t\t/* ESP32-OS (Y3): Klassenliste dem neuen Wert anpassen */\n\
             \t\tif (namespace == NULL && dom_string_isequal(name, doc->class_string)) {\n\
             \t\t\terr = _dom_element_create_classes(element, dom_string_data(value));\n\
             \t\t\tif (err != DOM_NO_ERR)\n\
             \t\t\t\treturn err;\n\
             \t\t}\n",
            ),
            (
                "dom_exception _dom_element_set_attr(struct dom_element *element,\n\t\tdom_string *namespace, dom_string *name, dom_string *value)\n{\n",
                "/* ESP32-OS: Ein neues Attribut an einem Element, das noch nirgends hängt und\n * keine Zuhörer hat, bemerkt niemand (so entsteht jedes Element einer Seite).\n * Nur ein <style> liest NetSurf dabei schon (html/dom_event.c). */\nstatic bool ns_still(const dom_node_internal *e)\n{\n\treturn e->parent == NULL && e->eti.listeners == NULL &&\n\t\t!(dom_string_byte_length(e->name) == 5 &&\n\t\t  strncasecmp(dom_string_data(e->name), \"style\", 5) == 0);\n}\n\ndom_exception _dom_element_set_attr(struct dom_element *element,\n\t\tdom_string *namespace, dom_string *name, dom_string *value)\n{\n",
            ),
            (
                "\t\tdoc = dom_node_get_owner(element);\n\t\terr = _dom_dispatch_attr_modified_event(doc, e, NULL, value,\n\t\t\t\t(dom_event_target *) attr, name, \n",
                "\t\tdoc = dom_node_get_owner(element);\n\t\tstill = ns_still(e);\n\t\tif (!still)\n\t\t\terr = _dom_dispatch_attr_modified_event(doc, e, NULL, value,\n\t\t\t\t(dom_event_target *) attr, name, \n",
            ),
            (
                "\t\tstruct dom_document *doc;\n\t\tbool success = true;\n\n\t\terr = _dom_attr_create(e->owner, name, namespace, NULL,\n",
                "\t\tstruct dom_document *doc;\n\t\tbool success = true, still;\n\n\t\terr = _dom_attr_create(e->owner, name, namespace, NULL,\n",
            ),
            (
                "\t\terr = dom_node_dispatch_node_change_event(doc,\n\t\t\t\tattr, element, DOM_MUTATION_ADDITION, &success);\n",
                "\t\tif (!still)\n\t\t\terr = dom_node_dispatch_node_change_event(doc,\n\t\t\t\tattr, element, DOM_MUTATION_ADDITION, &success);\n",
            ),
            (
                "\t\tdom_node_unref(attr);\n\t\tdom_node_remove_pending(attr);\n\n\t\tsuccess = true;\n\t\terr = _dom_dispatch_subtree_modified_event(doc,\n",
                "\t\tdom_node_unref(attr);\n\t\tdom_node_remove_pending(attr);\n\t\tif (still)\n\t\t\treturn DOM_NO_ERR;\n\n\t\tsuccess = true;\n\t\terr = _dom_dispatch_subtree_modified_event(doc,\n",
            ),
        ],
    )
}

fn dom_textarea_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "../libdom/src/html/html_text_area_element.c",
        "dom_html_text_area_element.c",
        &[
            (
                "\tif (ele->value_set == false) {\n\t\terr = dom_node_get_text_content((dom_node *)ele,\n\t\t\t\t\t\t&ele->value);\n\t\tif (err == DOM_NO_ERR) {\n\t\t\tele->default_value_set = true;\n",
                "\tif (ele->value_set == false) {\n\
                 \t\t/* ESP32-OS (B7): vorigen Text freigeben */\n\
                 \t\tdom_string *inhalt = NULL;\n\
                 \t\terr = dom_node_get_text_content((dom_node *)ele, &inhalt);\n\
                 \t\tif (err == DOM_NO_ERR) {\n\
                 \t\t\tif (ele->value != NULL)\n\
                 \t\t\t\tdom_string_unref(ele->value);\n\
                 \t\t\tele->value = inhalt;\n\
                 \t\t\tele->default_value_set = true;\n",
            ),
            (
                "\treturn dom_node_set_text_content((dom_node *)ele, ele->value);\n}\n",
                "\t/* ESP32-OS (B7): Inhalt (= Vorgabe) bleibt */\n\treturn DOM_NO_ERR;\n}\n",
            ),
        ],
    )
}

/// `content/urldb.c` als Kopie (B7, Cookie-Fix in urldb.c): ist die lokale
/// Datei `urldb_fix.local.txt` da (nicht im Repo; Zeilen: Originaltext,
/// Ersatz, erwartete Anzahl), wird sie angewandt und `cfg(ns_cookie_fix)`
/// gesetzt (zugehöriger Test lokal); sonst unverändert wie bei NetSurf.
/// libhubbub `src/tokeniser/entities.c` als geprüfte Kopie (Z74, Z81): der
/// Suchbaum der HTML-Zeichennamen (`&auml;` …) hatte 11 631 Knoten zu 20,
/// dann 10 Byte (116 KB). Jetzt stehen die 2137 Namen sortiert, jeder nur mit
/// dem, was beim vorigen anders war, und der Stand der Suche ist der Bereich der
/// Namen, die noch passen (14 KB). Der Test `zeichennamen_wie_original` vergleicht mit dem Original.
fn hubbub_zeichen_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let inc = q.join("libhubbub/src/tokeniser/entities.inc");
    println!("cargo:rerun-if-changed={}", inc.display());
    let mut knoten: Vec<[i64; 5]> = Vec::new();
    for z in std::fs::read_to_string(&inc).expect("entities.inc").lines() {
        let Some(z) = z.trim().strip_prefix('{').and_then(|z| z.split('}').next()) else { continue };
        let w: Vec<i64> = z.split(',').map(|w| w.trim()).map(|w| w.strip_prefix("0x").map_or_else(|| w.parse(), |h| i64::from_str_radix(h, 16)).expect("entities.inc: Zahl")).collect();
        knoten.push(w.try_into().expect("entities.inc: fünf Zahlen"));
    }
    assert!(knoten.len() > 10_000, "entities.inc: nur {} Knoten gelesen", knoten.len());
    // Baum ablaufen: ein Name endet, wo „eq“ auf einen Knoten mit 0 zeigt
    let mut namen: Vec<(Vec<u8>, i64)> = Vec::new();
    let mut offen: Vec<(i64, Vec<u8>)> = vec![(0, Vec::new())];
    while let Some((p, name)) = offen.pop() {
        if p < 0 {
            continue;
        }
        let [c, lt, eq, gt, wert] = knoten[p as usize];
        offen.push((lt, name.clone()));
        offen.push((gt, name.clone()));
        if c == 0 {
            namen.push((name, wert));
        } else {
            let mut n = name;
            n.push(u8::try_from(c).expect("Zeichen"));
            offen.push((eq, n));
        }
    }
    namen.sort();
    assert!(namen.len() > 2000 && namen.len() < 4096 && namen.iter().all(|n| (1..127).contains(&n.0.len()) && n.0.is_ascii()));
    let zahlen = |v: &mut dyn Iterator<Item = i64>| {
        let v: Vec<String> = v.map(|z| z.to_string()).collect();
        v.chunks(24).map(|z| format!("\t{},\n", z.join(","))).collect::<String>()
    };
    // Je Name: Kopf (Zeichen wie beim Namen davor << 3 | Zahl der weiteren, 7 =
    // steht im nächsten Byte), dann die weiteren; Bit 7 = danach „;“. Alle 64
    // Namen steht einer ganz da, seine Stelle in `zeichen_ort`.
    let (mut texte, mut orte, mut davor) = (Vec::<i64>::new(), Vec::<i64>::new(), Vec::new());
    for (i, (n, _)) in namen.iter().enumerate() {
        if i % 64 == 0 {
            orte.push(texte.len() as i64);
            davor.clear();
        }
        let gleich = n.iter().zip(&davor).take_while(|(a, b)| a == b).count();
        let mut rest: Vec<i64> = n[gleich..].iter().map(|z| i64::from(*z)).collect();
        if rest.len() > 1 && rest.last() == Some(&i64::from(b';')) {
            rest.pop();
            *rest.last_mut().expect("Zeichen") |= 0x80;
        }
        assert!(gleich < 32 && n.len() < 40 && !rest.is_empty());
        texte.push(((gleich << 3) | rest.len().min(7)) as i64);
        if rest.len() >= 7 {
            texte.push(rest.len() as i64);
        }
        texte.extend(rest);
        davor.clone_from(n);
    }
    assert!(texte.len() < 65536);
    // Zeichen über 0xFFFF (mathematische Buchstaben, U+1Dxxx) stehen als
    // 0xExxx: dort liegt sonst nichts
    let wert = |w: i64| match w {
        0x1D000..=0x1DFFF => w - 0x1D000 + 0xE000,
        0..0xE000 | 0xF000..=0xFFFF => w,
        _ => panic!("entities.inc: Zeichen {w:#x}"),
    };
    let tabellen = format!(
        "/* Namen, sortiert; Aufbau siehe build.rs, hubbub_zeichen_kopie */\n#define NS_ZEICHEN_ZAHL {}\n#define NS_ZEICHEN_BLOECKE {}\nstatic const uint8_t zeichen_text[] = {{\n{}}};\nstatic const uint16_t zeichen_ort[] = {{\n{}}};\nstatic const uint16_t zeichen_wert[] = {{\n{}}};\n",
        namen.len(),
        orte.len(),
        zahlen(&mut texte.iter().copied()),
        zahlen(&mut orte.iter().copied()),
        zahlen(&mut namen.iter().map(|n| wert(n.1))),
    );
    let quelle = std::fs::read_to_string(q.join("libhubbub/src/tokeniser/entities.c")).expect("entities.c").replace("\r\n", "\n");
    let teil = |von: &str, bis: &str| {
        let a = quelle.find(von).unwrap_or_else(|| panic!("entities.c: {von:?} fehlt"));
        let b = quelle[a..].find(bis).unwrap_or_else(|| panic!("entities.c: {bis:?} fehlt")) + a;
        quelle[a..b].to_string()
    };
    let typ = teil("/** Node in our entity tree */\n", "#include \"entities.inc\"\n");
    let suche = teil("\tbool match = false;\n\tint32_t p;\n", "}\n\n/**\n * Step-wise search for an entity in the dictionary\n");
    kopie_aus(
        &q.join("libhubbub"),
        ziel,
        "src/tokeniser/entities.c",
        "entities.c",
        &[(&typ, ""), ("#include \"entities.inc\"\n", &tabellen), (&suche, ZEICHEN_SUCHE)],
    )
}

/// Rumpf von `hubbub_entity_tree_search_step` über die sortierten Namen.
const ZEICHEN_SUCHE: &str = "\t/* ESP32-OS (Z81): Stand = erster Name (12 Bit), Ende (12 Bit), Tiefe
\t * (6 Bit), Bit 30 = der erste ist ganz: diese Namen beginnen mit den
\t * bisherigen Zeichen */
\tuint32_t von = 0, bis = NS_ZEICHEN_ZAHL, tiefe = 0, i, ort, gefunden = 0, ende = 0;
\tbool ganz = false;
\tuint8_t name[48];

\tif (result == NULL || context == NULL)
\t\treturn HUBBUB_BADPARM;

\tif (*context != -1) {
\t\tvon = *context & 0xfff;
\t\tbis = *context >> 12 & 0xfff;
\t\ttiefe = *context >> 24 & 0x3f;
\t\tganz = *context >> 30 & 1;
\t}
\tif (c == 0) {
\t\t/* wie bisher: 0 nach einem ganzen Namen trifft */
\t\t*context = -1;
\t\treturn ganz ? HUBBUB_OK : HUBBUB_INVALID;
\t}
\t/* der Block mit dem ersten Namen; am Anfang der letzte, der nicht
\t * schon nach `c` beginnt */
\ti = von / 64;
\tif (tiefe == 0)
\t\tfor (; i + 1 < NS_ZEICHEN_BLOECKE; i++) {
\t\t\tort = zeichen_ort[i + 1];
\t\t\tif ((zeichen_text[ort + ((zeichen_text[ort] & 7) == 7 ? 2 : 1)] & 0x7f) >= c)
\t\t\t\tbreak;
\t\t}
\tort = zeichen_ort[i];
\tganz = false;
\tfor (i *= 64; i < bis; i++) {
\t\tuint32_t n = zeichen_text[ort] >> 3, rest = zeichen_text[ort] & 7;
\t\tort++;
\t\tif (rest == 7)
\t\t\trest = zeichen_text[ort++];
\t\tfor (; rest > 0; rest--, ort++) {
\t\t\tname[n++] = zeichen_text[ort] & 0x7f;
\t\t\tif (zeichen_text[ort] & 0x80)
\t\t\t\tname[n++] = ';';
\t\t}
\t\tname[n] = 0;
\t\tif (i < von || name[tiefe] < c)
\t\t\tcontinue;
\t\tif (name[tiefe] > c)
\t\t\tbreak;
\t\tif (ende == 0) {
\t\t\tgefunden = i;
\t\t\tganz = n == tiefe + 1;
\t\t}
\t\tende = i + 1;
\t}
\tif (ende == 0) {
\t\t*context = -1;
\t\treturn HUBBUB_INVALID;
\t}
\t*context = (int32_t)(gefunden | ende << 12 | (tiefe + 1) << 24 | (uint32_t)ganz << 30);
\tif (!ganz)
\t\treturn HUBBUB_NEEDDATA;
\ti = zeichen_wert[gefunden];
\t*result = i >= 0xe000 && i < 0xf000 ? i - 0xe000 + 0x1d000 : i;
\treturn HUBBUB_OK;
";

/// `utils/idna.c` als geprüfte Kopie (Z74): internationale Domains mit den
/// Unicode-Tabellen von QuickJS (c/qjs/quickjs-amalgam.c) statt utf8proc.
/// Regeln und Tabellen von IDNA 2008 bleiben wie upstream; dazu – falls
/// vorhanden – lokale Änderungen (`idna_fix.local.txt`, siehe
/// [`lokale_aenderungen`]).
fn idna_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let datei = kopie_mit(
        q,
        ziel,
        "utils/idna.c",
        "idna.c",
        &[
            ("#include <libutf8proc/utf8proc.h>\n", IDNA_UNICODE),
            ("#include \"utils/idna_props.h\"\n", &format!("/* aus utils/idna_props.h, gepackt */\n{}\n", idna_tabellen(q))),
            (
                "\tconst idna_table *t;\n\n\tt = idna_derived;\n\twhile (t->p.property) {\n\t\tif ((cp >= t->start) && (cp <= t->end)) {\n\t\t\treturn t->p.property;\n\t\t}\n\t\tt++;\n\t};\n\n\treturn IDNA_P_DISALLOWED;\n",
                "\tint e = cp < 0 ? 0 : idna__bereich(idna_derived, sizeof(idna_derived), cp);\n\n\treturn e ? (idna_property)e : IDNA_P_DISALLOWED;\n",
            ),
            (
                "\tconst idna_table *t;\n\n\tt = idna_joiningtype;\n\twhile (t->p.jt) {\n\t\tif ((cp >= t->start) && (cp <= t->end)) {\n\t\t\treturn t->p.jt;\n\t\t}\n\t\tt++;\n\t};\n\n\treturn IDNA_UNICODE_JT_U;\n",
                "\treturn cp < 0 ? IDNA_UNICODE_JT_U : (idna_unicode_jt)idna__bereich(idna_joiningtype, sizeof(idna_joiningtype), cp);\n",
            ),
            ("\tconst utf8proc_property_t *unicode_props;\n\tidna_unicode_jt joining_type;\n", "\tidna_unicode_jt joining_type;\n"),
            ("\tconst utf8proc_property_t *unicode_props;\n\tidna_property idna_prop;\n", "\tidna_property idna_prop;\n"),
            (
                "\t\tunicode_props = utf8proc_get_property(label[index - 1]);\n\t\tif (unicode_props->combining_class == IDNA_UNICODE_CCC_VIRAMA) {\n\t\t\treturn true;\n\t\t}\n\n\t\tmatch = false;\n",
                "\t\tif (ns_unicode_klasse(label[index - 1]) == IDNA_UNICODE_CCC_VIRAMA) {\n\t\t\treturn true;\n\t\t}\n\n\t\tmatch = false;\n",
            ),
            (
                "\t\tunicode_props = utf8proc_get_property(label[index - 1]);\n\t\tif (unicode_props->combining_class == IDNA_UNICODE_CCC_VIRAMA) {\n\t\t\treturn true;\n\t\t}\n\t\treturn false;\n",
                "\t\tif (ns_unicode_klasse(label[index - 1]) == IDNA_UNICODE_CCC_VIRAMA) {\n\t\t\treturn true;\n\t\t}\n\t\treturn false;\n",
            ),
            (
                "\tint32_t *nfc_label;\n\tssize_t nfc_size;\n\n\tnfc_label = malloc(len * 4);\n\tif (nfc_label == NULL) {\n\t\treturn NSERROR_NOMEM;\n\t}\n\n\tnfc_size = utf8proc_decompose((const uint8_t *)utf8_label, len,\n\t\tnfc_label, len * 4, UTF8PROC_STABLE | UTF8PROC_COMPOSE);\n\tif (nfc_size < 0) {\n\t\treturn NSERROR_NOMEM;\n\t}\n\n\tnfc_size = utf8proc_normalize_utf32(nfc_label, nfc_size,\n\t\tUTF8PROC_STABLE | UTF8PROC_COMPOSE);\n\tif (nfc_size < 0) {\n\t\treturn NSERROR_NOMEM;\n\t}\n",
                "\tint32_t *nfc_label;\n\tssize_t nfc_size;\n\n\tnfc_label = malloc(len * 4);\n\tif (nfc_label == NULL) {\n\t\treturn NSERROR_NOMEM;\n\t}\n\n\tnfc_size = ns_utf8_lesen((const uint8_t *)utf8_label, len, nfc_label);\n\tif (nfc_size >= 0) {\n\t\tnfc_size = ns_nfc(&nfc_label, nfc_size);\n\t}\n\tif (nfc_size < 0) {\n\t\tfree(nfc_label);\n\t\treturn NSERROR_NOMEM;\n\t}\n",
            ),
            (
                "\tnfc_label = malloc(1 + ucs4_len * 4);\n\tif (nfc_label == NULL) {\n\t\treturn NSERROR_NOMEM;\n\t}\n\tmemcpy(nfc_label, ucs4_label, ucs4_len * 4);\n\n\tnfc_size = utf8proc_reencode(nfc_label, ucs4_len,\n\t\tUTF8PROC_STABLE | UTF8PROC_COMPOSE);\n\tif (nfc_size < 0) {\n\t\treturn NSERROR_NOMEM;\n\t}\n",
                "\tnfc_label = malloc(1 + ucs4_len * 4);\n\tif (nfc_label == NULL) {\n\t\treturn NSERROR_NOMEM;\n\t}\n\tmemcpy(nfc_label, ucs4_label, ucs4_len * 4);\n\n\tnfc_size = ns_nfc(&nfc_label, nfc_size);\n\tif (nfc_size < 0) {\n\t\tfree(nfc_label);\n\t\treturn NSERROR_NOMEM;\n\t}\n\tnfc_size = ns_utf8_schreiben(nfc_label, nfc_size);\n",
            ),
            (
                "\tunicode_props = utf8proc_get_property(label[0]);\n\n\tif ((unicode_props->category == UTF8PROC_CATEGORY_MN) ||\n\t\t(unicode_props->category == UTF8PROC_CATEGORY_MC) ||\n\t\t(unicode_props->category == UTF8PROC_CATEGORY_ME)) {\n",
                "\tif (len > 0 && ns_unicode_kombinierend(label[0], ns_neu)) {\n",
            ),
            (
                "\tucs4_len = utf8proc_normalize_utf32(ucs4, u_ucs4_len,\n\t\tUTF8PROC_STABLE | UTF8PROC_COMPOSE);\n",
                "\tucs4_len = ns_nfc(&ucs4, u_ucs4_len);\n",
            ),
            // Voller Speicher
            (
                "\t*ace_host = strdup(fqdn);\n",
                "\t*ace_host = strdup(fqdn);\n\tif (*ace_host == NULL)\n\t\treturn NSERROR_NOMEM;\n",
            ),
            (
                "\t*host = strdup(fqdn);\n",
                "\t*host = strdup(fqdn);\n\tif (*host == NULL)\n\t\treturn NSERROR_NOMEM;\n",
            ),
        ],
    );
    lokale_aenderungen(&datei, "idna_fix.local.txt");
    datei
}

/// Die Unicode-Tabellen von IDNA 2008 (`utils/idna_props.h`, 2838 und 460
/// Bereiche zu 12 Byte) als Folge von Bereichen: Eigenschaft in den oberen
/// drei Bits, Länge − 1 in den unteren fünf (31 = drei Byte folgen). Lücken
/// haben die Eigenschaft 0, wie „nicht gefunden“ (Z81: 40 KB → 5 KB).
fn idna_tabellen(q: &Path) -> String {
    let h = q.join("netsurf/utils/idna_props.h");
    println!("cargo:rerun-if-changed={}", h.display());
    let h = std::fs::read_to_string(&h).expect("idna_props.h").replace("\r\n", "\n");
    let typen = &h[h.find("typedef enum idna_property {").expect("idna_property")..h.find("typedef struct idna_table {").expect("idna_table")];
    let nummer = |name: &str| -> u8 {
        let z = typen.lines().find(|z| z.split_whitespace().next() == Some(name)).unwrap_or_else(|| panic!("{name}"));
        z.split('=').nth(1).and_then(|z| z.trim().trim_end_matches(',').parse().ok()).expect("Nummer")
    };
    let mut t = typen.to_string();
    for tabelle in ["idna_derived", "idna_joiningtype"] {
        let a = h.find(&format!("idna_table {tabelle}[] = {{\n")).expect("Tabelle");
        let mut bytes: Vec<u8> = Vec::new();
        let mut dazu = |e: u8, n: u32| {
            assert!(e < 8 && n > 0 && n < 1 << 24);
            if n < 32 {
                bytes.push(e << 5 | (n - 1) as u8);
            } else {
                bytes.push(e << 5 | 31);
                bytes.extend_from_slice(&n.to_le_bytes()[..3]);
            }
        };
        let mut bereiche: Vec<(u32, u32, u8)> = Vec::new();
        for z in h[a..].lines().skip(1).take_while(|z| !z.starts_with("};")) {
            let z = z.trim().trim_start_matches('{');
            let w: Vec<&str> = z.split(',').map(str::trim).collect();
            let zahl = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).expect("idna_props.h: Zahl");
            let (von, bis) = (zahl(w[0]), zahl(w[1]));
            let e = w[2].split('=').nth(1).expect("Eigenschaft").trim().trim_end_matches('}').trim();
            if e == "0" {
                break;
            }
            bereiche.push((von, bis, nummer(e)));
        }
        // die zweite Tabelle ist nach Eigenschaft geordnet
        bereiche.sort_unstable();
        let mut naechstes = 0u32;
        for (von, bis, e) in bereiche {
            assert!(von >= naechstes && bis >= von, "idna_props.h: Bereiche ab {von:#x} überschneiden sich");
            if von > naechstes {
                dazu(0, von - naechstes);
            }
            dazu(e, bis - von + 1);
            naechstes = bis + 1;
        }
        assert!(bytes.len() > 300, "{tabelle}");
        let b: Vec<String> = bytes.iter().map(u8::to_string).collect();
        t += &format!("static const uint8_t {tabelle}[] = {{\n{}}};\n\n", b.chunks(32).map(|z| format!("\t{},\n", z.join(","))).collect::<String>());
    }
    t + "/* Eigenschaft von `cp` in einer gepackten Tabelle (0 = keine) */
static int idna__bereich(const uint8_t *t, size_t n, int32_t cp)
{
\tint32_t ende = 0;
\tsize_t i = 0;

\twhile (i < n) {
\t\tint e = t[i] >> 5;
\t\tint32_t l = (t[i++] & 31) + 1;
\t\tif (l == 32) {
\t\t\tl = t[i] | t[i + 1] << 8 | t[i + 2] << 16;
\t\t\ti += 3;
\t\t}
\t\tende += l;
\t\tif (cp < ende)
\t\t\treturn e;
\t}
\treturn 0;
}
"
}

/// Ersatz für utf8proc in `utils/idna.c`: UTF-8 streng lesen und schreiben,
/// Normalform C über QuickJS.
const IDNA_UNICODE: &str = "/* ESP32-OS Z74: c/qjs/quickjs-amalgam.c */
typedef void *ns_neu_fn(void *egal, void *alt, size_t n);
int ns_unicode_klasse(uint32_t c);
int ns_unicode_kombinierend(uint32_t c, ns_neu_fn *neu);
int ns_unicode_nfc(const uint32_t *src, int n, uint32_t *ziel, int platz, ns_neu_fn *neu);

static void *ns_neu(void *egal, void *alt, size_t n)
{
	if (n == 0) {
		free(alt);
		return NULL;
	}
	return realloc(alt, n);
}

/* `*s` (mit malloc angelegt, n Zeichen) durch seine Normalform C ersetzen;
 * liefert die neue Länge, negativ = Fehler (`*s` bleibt). Sie ist höchstens
 * dreimal so lang. Der Platz reicht danach auch für UTF-8 samt Nullbyte. */
static ssize_t ns_nfc(int32_t **s, size_t n)
{
	int32_t *z;
	int k;
	if (n > 4096)
		return -1;
	z = malloc(n * 16 + 4);
	if (z == NULL)
		return -1;
	k = ns_unicode_nfc((const uint32_t *)*s, (int)n, (uint32_t *)z, (int)(n * 4), ns_neu);
	if (k < 0) {
		free(z);
		return -1;
	}
	free(*s);
	*s = z;
	return k;
}

/* UTF-8 nach UCS-4 (höchstens `len` Zeichen), negativ = ungültig: zu lange
 * Formen, Ersatzzeichen, über U+10FFFF, abgeschnitten */
static ssize_t ns_utf8_lesen(const uint8_t *s, size_t len, int32_t *aus)
{
	static const int32_t kleinste[] = { 0, 0, 0x80, 0x800, 0x10000 };
	size_t i = 0;
	ssize_t n = 0;
	while (i < len) {
		uint8_t b = s[i];
		int k = b < 0x80 ? 1 : (b & 0xE0) == 0xC0 ? 2 : (b & 0xF0) == 0xE0 ? 3 : (b & 0xF8) == 0xF0 ? 4 : 0;
		int32_t c;
		int j;
		if (k == 0 || (size_t)k > len - i)
			return -1;
		c = k == 1 ? b : b & (0x7F >> k);
		for (j = 1; j < k; j++) {
			if ((s[i + j] & 0xC0) != 0x80)
				return -1;
			c = c << 6 | (s[i + j] & 0x3F);
		}
		if (c < kleinste[k] || c > 0x10FFFF || (c >= 0xD800 && c < 0xE000))
			return -1;
		aus[n++] = c;
		i += (size_t)k;
	}
	return n;
}

/* `n` Zeichen an Ort und Stelle nach UTF-8 (nie länger als 4 Byte je
 * Zeichen, der Schreibzeiger überholt also nicht) mit Nullbyte; was es
 * nicht gibt, fällt weg */
static ssize_t ns_utf8_schreiben(int32_t *p, ssize_t n)
{
	uint8_t *z = (uint8_t *)p;
	size_t l = 0;
	ssize_t i;
	for (i = 0; i < n; i++) {
		uint32_t c = (uint32_t)p[i];
		if (c < 0x80) {
			z[l++] = c;
		} else if (c < 0x800) {
			z[l++] = 0xC0 | c >> 6;
			z[l++] = 0x80 | (c & 0x3F);
		} else if (c < 0x10000) {
			z[l++] = 0xE0 | c >> 12;
			z[l++] = 0x80 | (c >> 6 & 0x3F);
			z[l++] = 0x80 | (c & 0x3F);
		} else if (c < 0x110000) {
			z[l++] = 0xF0 | c >> 18;
			z[l++] = 0x80 | (c >> 12 & 0x3F);
			z[l++] = 0x80 | (c >> 6 & 0x3F);
			z[l++] = 0x80 | (c & 0x3F);
		}
	}
	z[l] = 0;
	return (ssize_t)l;
}
";

/// Lokale Änderungen an einer erzeugten Kopie (Dateien `*.local.txt`, nicht
/// im Repo; siehe [`urldb_kopie`]): je drei Zeilen – alter Text, neuer
/// Text, erwartete Anzahl. Ohne die Datei geschieht nichts.
fn lokale_aenderungen(datei: &Path, name: &str) {
    let fix = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    println!("cargo:rerun-if-changed={}", fix.display());
    let Ok(f) = std::fs::read_to_string(&fix) else { return };
    let mut t = std::fs::read_to_string(datei).expect("Kopie");
    let z: Vec<&str> = f.lines().collect();
    assert!(!z.is_empty() && z.len() % 3 == 0, "{name}: je drei Zeilen erwartet");
    for a in z.chunks(3) {
        let anzahl: usize = a[2].trim().parse().unwrap_or_else(|_| panic!("{name}: Anzahl"));
        assert_eq!(t.matches(a[0]).count(), anzahl, "{name}: Stellen nicht wie erwartet");
        t = t.replace(a[0], a[1]);
    }
    std::fs::write(datei, t).expect("Kopie");
}

const URLDB_DATEIEN: &str = "
struct ns_datei *ns_datei_auf(const char *name, const char *art); /* c/lesezeichen.c */
int ns_datei_druck(struct ns_datei *d, const char *form, ...);
char *ns_datei_zeile(char *s, int n, struct ns_datei *d);
int ns_datei_zu(struct ns_datei *d);
#undef FILE
#undef fopen
#undef fprintf
#undef fgets
#undef fclose
#define FILE struct ns_datei
#define fopen ns_datei_auf
#define fprintf ns_datei_druck
#define fgets ns_datei_zeile
#define fclose ns_datei_zu
";

fn urldb_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("netsurf/content/urldb.c");
    println!("cargo:rerun-if-changed={}", quelle.display());
    println!("cargo:rustc-check-cfg=cfg(ns_cookie_fix)");
    let fix = Path::new(env!("CARGO_MANIFEST_DIR")).join("urldb_fix.local.txt");
    println!("cargo:rerun-if-changed={}", fix.display());
    let mut t = std::fs::read_to_string(&quelle).expect("urldb.c").replace("\r\n", "\n");
    if let Ok(f) = std::fs::read_to_string(&fix) {
        let z: Vec<&str> = f.lines().collect();
        assert!(z.len() >= 3, "urldb_fix.local.txt: drei Zeilen erwartet");
        let anzahl: usize = z[2].trim().parse().expect("urldb_fix.local.txt: Anzahl");
        assert_eq!(t.matches(z[0]).count(), anzahl, "urldb.c: Stellen für urldb_fix.local.txt nicht wie erwartet");
        t = t.replace(z[0], z[1]);
        println!("cargo:rustc-cfg=ns_cookie_fix");
    }
    // Voller Speicher: was fehlt, wird nicht eingetragen
    for (alt, neu) in [
        ("\t\t/* 4.2.2:i Cookie must have NAME and VALUE */\n\t\tif (!c->name || !c->value) {\n", "\t\tif (!c->name || !c->value || !c->path || !c->domain) {\n"),
        ("\tassert(scheme && host && url);\n\n\td = (struct path_data *) &host->paths;\n", "\tif (path_query == NULL)\n\t\treturn NULL;\n\td = (struct path_data *) &host->paths;\n"),
        ("\t\td = urldb_add_host_node(host, d);\n\n", "\t\td = urldb_add_host_node(host, d);\n\t\tif (d == NULL)\n\t\t\treturn NULL;\n\n"),
        ("\t\t\t\tassert(p->url);\n\n\t\t\t\tif (!url_callback(p->url,\n", "\t\t\t\tif (p->url != NULL && !url_callback(p->url,\n"),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "urldb.c: Originaltext nicht (genau einmal) gefunden");
        t = t.replacen(alt, neu, 1);
    }
    // Verlauf und Cookies gehen über c/lesezeichen.c: Der Browser wartet nicht,
    // bis sie im Flash stehen
    let letzte = "#include \"content/urldb.h\"\n";
    assert_eq!(t.matches(letzte).count(), 1, "urldb.c: letzte Zeile mit #include");
    t = t.replacen(letzte, &format!("{letzte}{URLDB_DATEIEN}"), 1);
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (urldb_kopie) aus content/urldb.c. */\n{t}");
    let datei = ziel.join("urldb.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("urldb.c");
    }
    datei
}

/// `content/llcache.c` als geprüfte Kopie (B3): am Ende jedes Aufräumens
/// (`llcache_clean`) Gesamtgrösse, Grenze und den freigebbaren Teil
/// (Objekte ohne Nutzer und ohne laufenden Abruf) festhalten – die Grenze
/// gilt für diesen Teil; was eine Seite gerade nutzt, bleibt.
/// `content/handlers/image/image_cache.c` als geprüfte Kopie (Y1): NetSurf
/// verwirft dekodierte Bilder nur im Hintergrund (alle 10 s, zufällig die
/// Hälfte, nur über der Grenze) und rechnet mit der Grösse des
/// Originalbildes statt der (verkleinerten, c/bild.c) Bitmap. Bei
/// Bilderseiten (20min.ch) füllten die Bitmaps so den Heap.
/// Jetzt: vor jedem Dekodieren werden Bilder, die seit NS_BILD_SICHTBAR_MS
/// nicht gezeichnet wurden (also ausserhalb der Sicht), verworfen, älteste
/// zuerst, bis die Grenze minus Hysterese erreicht ist; scheitert das
/// Dekodieren (Speicher), wird alles ausserhalb der Sicht verworfen und
/// einmal neu versucht. Sichtbare Bilder bleiben immer. Wird ein
/// verworfenes Bild wieder sichtbar, dekodiert es der Zeichenweg neu.
fn image_cache_kopie(q: &Path, ziel: &Path) -> PathBuf {
    kopie_mit(
        q,
        ziel,
        "content/handlers/image/image_cache.c",
        "image_cache_esp32os.c",
        &[
            (
                "#include \"image/image.h\"\n",
                "#include \"image/image.h\"\n#include <nsutils/time.h>\n",
            ),
            (
                "\tint conversion_count; /**< Number of times image has been converted */\n};\n",
                "\tint conversion_count; /**< Number of times image has been converted */\n\
                 \tuint64_t ns_zuletzt_ms; /**< ESP32-OS (Y1): zuletzt gezeichnet */\n\
                 \tunsigned ns_durchlauf; /**< ESP32-OS: in diesem Durchlauf (c/ohne_js.c) */\n\
                 \tbool ns_kaputt; /**< ESP32-OS (Y1): Dekodieren scheitert auch mit Platz */\n};\n",
            ),
            (
                "\tcentry->bitmap_age = image_cache->current_age;\n\tcentry->conversion_count++;\n",
                "\t/* ESP32-OS (Y1): Grösse der tatsächlichen Bitmap (c/bild.c verkleinert\n\
                 \t * grosse Bilder), nicht die des Originals */\n\
                 \tif (centry->bitmap != NULL)\n\
                 \t\tcentry->bitmap_size = guit->bitmap->get_rowstride(centry->bitmap) *\n\
                 \t\t\t\t      (size_t)guit->bitmap->get_height(centry->bitmap);\n\
                 \tcentry->bitmap_age = image_cache->current_age;\n\tcentry->conversion_count++;\n",
            ),
            (
                "\tif (bitmap != NULL) {\n\t\tif (centry->bitmap != NULL) {\n\t\t\tguit->bitmap->destroy(centry->bitmap);\n\t\t} else {\n\t\t\timage_cache_stats_bitmap_add(centry);\n\t\t}\n\t\tcentry->bitmap = bitmap;\n\t} else {\n",
                "\tif (bitmap != NULL) {\n\
                 \t\t/* ESP32-OS (Y1): alte Bitmap samt Grösse abziehen, neue mit\n\
                 \t\t * ihrer Grösse zählen. Frei wird die alte erst nach dem\n\
                 \t\t * laufenden Zeichnen: Sie steht vielleicht noch auf der\n\
                 \t\t * Liste von knockout.c (ein SVG in zwei Grössen) */\n\
                 \t\tif (centry->bitmap != NULL) {\n\
                 \t\t\tguit->misc->schedule(0, ns_bitmap_frei, centry->bitmap);\n\
                 \t\t\timage_cache->total_bitmap_size -= centry->bitmap_size;\n\
                 \t\t\timage_cache->bitmap_count--;\n\
                 \t\t}\n\
                 \t\tcentry->bitmap = bitmap;\n\
                 \t\timage_cache_stats_bitmap_add(centry);\n\
                 \t} else {\n",
            ),
            (
                "\timage_cache->params = *image_cache_parameters;\n",
                "\timage_cache->params = *image_cache_parameters;\n\
                 #ifdef NS_BILD_CACHE\n\
                 \t/* ESP32-OS (Y1): eigene Grenze für dekodierte Bilder */\n\
                 \timage_cache->params.limit = NS_BILD_CACHE;\n\
                 \timage_cache->params.hysteresis = NS_BILD_CACHE / 5;\n\
                 #endif\n\
                 \t{\n\
                 \t\t/* ESP32-OS (Y1, PC-Tests): Grenze per Umgebung */\n\
                 \t\tconst char *grenze = getenv(\"NS_BILD_GRENZE\");\n\
                 \t\tif (grenze != NULL && grenze[0] != '\\0') {\n\
                 \t\t\timage_cache->params.limit = (size_t)atol(grenze);\n\
                 \t\t\timage_cache->params.hysteresis = image_cache->params.limit / 5;\n\
                 \t\t}\n\
                 \t}\n",
            ),
            (
                "/* exported interface documented in image_cache.h */\nstruct bitmap *image_cache_get_bitmap(const struct content *c)\n{\n",
                "static void ns_bitmap_frei(void *b)\n{\n\tguit->bitmap->destroy(b);\n}\n\n\
                 /* ESP32-OS (Y1): feste Obergrenze, siehe esp32/netsurf/build.rs\n\
                 * (image_cache_kopie). Gezeichnet in den letzten NS_BILD_SICHTBAR_MS\n\
                 * heisst sichtbar und wird nie verworfen. Ebenso, was in diesem Durchlauf\n\
                 * gezeichnet wurde: Es steht vielleicht noch auf der Liste von knockout.c. */\n\
                 #define NS_BILD_SICHTBAR_MS 500u\n\
                 extern unsigned ns_durchlauf;\n\
                 static uint32_t ns_bild_verworfen, ns_bild_neu_versucht;\n\n\
                 /* Bitmaps ausserhalb der Sicht verwerfen (älteste zuerst), bis höchstens\n\
                 * `ziel` Byte belegt sind; Rückgabe: frei gewordene Byte */\n\
                 static size_t ns_bild_platz(const struct image_cache_entry_s *ausser, size_t ziel)\n{\n\
                 \tuint64_t jetzt;\n\
                 \tsize_t frei = 0;\n\
                 \tnsu_getmonotonic_ms(&jetzt);\n\
                 \twhile (image_cache->total_bitmap_size > ziel) {\n\
                 \t\tstruct image_cache_entry_s *e, *alt = NULL;\n\
                 \t\tfor (e = image_cache->entries; e != NULL; e = e->next) {\n\
                 \t\t\tif (e == ausser || e->bitmap == NULL || e->ns_durchlauf == ns_durchlauf || jetzt - e->ns_zuletzt_ms < NS_BILD_SICHTBAR_MS)\n\
                 \t\t\t\tcontinue;\n\
                 \t\t\tif (alt == NULL || e->ns_zuletzt_ms < alt->ns_zuletzt_ms)\n\
                 \t\t\t\talt = e;\n\
                 \t\t}\n\
                 \t\tif (alt == NULL)\n\
                 \t\t\tbreak;\n\
                 \t\tfrei += alt->bitmap_size;\n\
                 \t\timage_cache__free_bitmap(alt);\n\
                 \t\tns_bild_verworfen++;\n\
                 \t}\n\
                 \treturn frei;\n}\n\n\
                 /* Platz für eine neue Bitmap von `c` mit `n` Byte schaffen (c/svg.c) */\n\
                 void ns_bild_platz_fuer(const struct content *c, size_t n);\n\
                 void ns_bild_platz_fuer(const struct content *c, size_t n)\n{\n\
                 \tconst size_t ziel = image_cache->params.limit - image_cache->params.hysteresis;\n\
                 \tns_bild_platz(image_cache__find(c), n < ziel ? ziel - n : 0);\n}\n\n\
                 /* Bild dekodieren, vorher Platz schaffen; scheitert es, alles ausserhalb\n\
                 * der Sicht verwerfen und einmal neu versuchen */\n\
                 bool ns_bild_liegt(const struct content *c);\n\
                 bool ns_bild_liegt(const struct content *c)\n{\n\
                 \tconst struct image_cache_entry_s *e = image_cache__find(c);\n\
                 \treturn e != NULL && e->bitmap != NULL;\n}\n\n\
                 bool ns_bild_halb; /* darf das Bild halb so fein werden? (c/bild.c) */\n\
                 static struct bitmap *ns_bild_wandeln(struct image_cache_entry_s *centry)\n{\n\
                 \tstruct bitmap *b;\n\
                 \tsize_t n;\n\
                 \t/* (Datei fort: c/spaet.c holt sie neu) */\n\
                 \tif (content__get_source_data(centry->content, &n) == NULL)\n\
                 \t\treturn NULL;\n\
                 \tsize_t ziel = image_cache->params.limit - image_cache->params.hysteresis;\n\
                 \tns_bild_platz(centry, ziel);\n\
                 \tns_bild_halb = centry->ns_kaputt;\n\
                 \tb = centry->convert(centry->content);\n\
                 \tif (b == NULL && !centry->ns_kaputt) {\n\
                 \t\tif (ns_bild_platz(centry, 0) > 0)\n\
                 \t\t\tns_bild_neu_versucht++;\n\
                 \t\tns_bild_halb = true;\n\
                 \t\tb = centry->convert(centry->content);\n\
                 \t\t/* scheitert es auch mit Platz, liegt es am Bild: nicht jedes Mal\n\
                 \t\t * alle anderen Bilder verwerfen */\n\
                 \t\tif (b == NULL)\n\
                 \t\t\tcentry->ns_kaputt = true;\n\
                 \t}\n\
                 \tnsu_getmonotonic_ms(&centry->ns_zuletzt_ms);\n\
                 \tcentry->ns_durchlauf = ns_durchlauf;\n\
                 \treturn b;\n}\n\n\
                 /* Messwerte für das Board-Log (ns_takt) und die Tests: belegt, Grenze,\n\
                 * Höchststand (Byte), Anzahl, höchste Anzahl, verworfen, Neuversuche.\n\
                 * Nach dem Beenden (PC-Tests) die beim Beenden festgehaltenen Werte. */\n\
                 static uint32_t ns_bild_ende[7];\n\
                 void ns_bild_cache_stand(uint32_t *w)\n{\n\
                 \tint i;\n\
                 \tif (image_cache == NULL) {\n\
                 \t\tfor (i = 0; i < 7; i++)\n\
                 \t\t\tw[i] = ns_bild_ende[i];\n\
                 \t\treturn;\n\
                 \t}\n\
                 \tw[0] = (uint32_t)image_cache->total_bitmap_size;\n\
                 \tw[1] = (uint32_t)image_cache->params.limit;\n\
                 \tw[2] = (uint32_t)image_cache->max_bitmap_size;\n\
                 \tw[3] = (uint32_t)image_cache->bitmap_count;\n\
                 \tw[4] = (uint32_t)image_cache->max_bitmap_count;\n\
                 \tw[5] = ns_bild_verworfen;\n\
                 \tw[6] = ns_bild_neu_versucht;\n}\n\n\
                 /* exported interface documented in image_cache.h */\nstruct bitmap *image_cache_get_bitmap(const struct content *c)\n{\n",
            ),
            (
                "\tif (centry == NULL) {\n\t\treturn NULL;\n\t}\n\n\tif (centry->bitmap == NULL) {\n\t\tif (centry->convert != NULL) {\n\t\t\tcentry->bitmap = centry->convert(centry->content);\n\t\t}\n",
                "\tif (centry == NULL) {\n\t\treturn NULL;\n\t}\n\n\tif (centry->bitmap == NULL) {\n\t\tif (centry->convert != NULL) {\n\t\t\tcentry->bitmap = ns_bild_wandeln(centry); /* ESP32-OS (Y1) */\n\t\t}\n",
            ),
            (
                "\tif (centry->bitmap == NULL) {\n\t\tif (centry->convert != NULL) {\n\t\t\tcentry->bitmap = centry->convert(centry->content);\n\t\t}\n\n\t\tif (centry->bitmap != NULL) {\n\t\t\timage_cache_stats_bitmap_add(centry);\n\t\t\timage_cache->miss_count++;\n\t\t\timage_cache->miss_size += centry->bitmap_size;\n\t\t} else {\n\t\t\timage_cache->fail_count++;\n\t\t\timage_cache->fail_size += centry->bitmap_size;\n\t\t\treturn false;\n",
                "\tif (centry->bitmap == NULL) {\n\t\tif (centry->convert != NULL) {\n\t\t\tcentry->bitmap = ns_bild_wandeln(centry); /* ESP32-OS (Y1) */\n\t\t}\n\n\t\tif (centry->bitmap != NULL) {\n\t\t\timage_cache_stats_bitmap_add(centry);\n\t\t\timage_cache->miss_count++;\n\t\t\timage_cache->miss_size += centry->bitmap_size;\n\t\t} else {\n\t\t\timage_cache->fail_count++;\n\t\t\timage_cache->fail_size += centry->bitmap_size;\n\t\t\treturn false;\n",
            ),
            (
                "\tfree(image_cache);\n",
                "\t/* ESP32-OS (Y1): Messwerte für die Tests festhalten */\n\
                 \tns_bild_cache_stand(ns_bild_ende);\n\
                 \tfree(image_cache);\n\
                 \timage_cache = NULL;\n",
            ),
            (
                "\tcentry->redraw_age = image_cache->current_age;\n\n\treturn image_bitmap_plot",
                "\tcentry->redraw_age = image_cache->current_age;\n\
                 \tnsu_getmonotonic_ms(&centry->ns_zuletzt_ms); /* ESP32-OS (Y1): sichtbar */\n\
                 \tcentry->ns_durchlauf = ns_durchlauf;\n\n\treturn image_bitmap_plot",
            ),
        ],
    )
}

/// Y1 (c/spaet.c): `box_special.c` merkt `<img loading="lazy">` statt es
/// zu holen und lässt Bilder bei knappem Heap aus, `dom_event.c` holt
/// solche Bilder nicht schon beim Einfügen ins DOM (vorab, ohne Box – das
/// hielte die Datei ebenfalls fest), `redraw.c` holt beim
/// Zeichnen gemerkte Bilder in Reichweite der Sicht, `object.c` vergisst
/// das Gemerkte, wenn die Objekte einer Seite freigegeben werden.
fn spaet_kopie(q: &Path, ziel: &Path, datei: &str) -> PathBuf {
    let rel = format!("content/handlers/html/{datei}");
    let name = format!("{}_esp32os.c", datei.trim_end_matches(".c"));
    match datei {
        "box_special.c" => kopie_mit(
            q,
            ziel,
            &rel,
            &name,
            &[
                // `<button style="display: flex">`: Symbol und Schrift nebeneinander
                (
                    "\tgadget->box = box;\n\n\tbox->type = BOX_INLINE_BLOCK;\n",
                    "\tgadget->box = box;\n\n\tbox->type = box->type == BOX_FLEX || box->type == BOX_INLINE_FLEX ? BOX_INLINE_FLEX : BOX_INLINE_BLOCK;\n",
                ),
                // mit JavaScript gibt es auch den Kasten nicht (Rand, Farbe)
                (
                    "\t/* If scripting is enabled, do not display the contents of noscript */\n\tif (content->enable_scripting) {\n",
                    "\t/* If scripting is enabled, do not display the contents of noscript */\n\tif (content->enable_scripting) {\n\t\tbox->type = BOX_NONE;\n",
                ),
                (
                    "#include \"html/form_internal.h\"\n",
                    "#include \"html/form_internal.h\"\n#include \"ns_raster.h\"\n\
                     /* ESP32-OS (Y1): c/spaet.c */\n\
                     bool ns_bild_speicher_knapp(html_content *c);\n\
                     bool ns_spaet_attribut(dom_node *n);\n\
                     dom_string *ns_bildadresse(dom_node *n);\n\
                     bool ns_ist_video(dom_node *n);\n\
                     bool ns_spaet_merken(html_content *c, struct box *box, nsurl *url, content_type typen);\n\
                     /* c/svg.c */\n\
                     bool ns_svg_in_seite(dom_node *n, html_content *c, struct box *box, bool *kinder);\n",
                ),
                (
                    "\t\tres = box_textarea(node, content, box, convert_children);\n\t\tbreak;\n\n\tdefault:\n",
                    "\t\tres = box_textarea(node, content, box, convert_children);\n\t\tbreak;\n\n\
                     \tcase DOM_HTML_ELEMENT_TYPE_VIDEO:\n\tcase DOM_HTML_ELEMENT_TYPE__UNKNOWN:\n\t\tif (ns_ist_video(node)) {\n\t\t\tres = box_image(node, content, box, convert_children);\n\t\t\t*convert_children = false;\n\t\t} else {\n\t\t\tres = ns_svg_in_seite(node, content, box, convert_children);\n\t\t}\n\t\tbreak;\n\n\tdefault:\n",
                ),
                (
                    // Z25: box_select gibt das Feld bei Fehler oder ohne
                    // Optionen frei – auch ein Feld eines Formulars, das in
                    // dessen Liste und beim Neu-Layout in den gemerkten
                    // Feldern steht (c/neu_layout.c, ns_auswahl_aufgeben)
                    "static bool\nbox_select(dom_node *n,\n",
                    "/* ESP32-OS (Z25): c/neu_layout.c */\n\
                     void ns_auswahl_aufgeben(struct form_control *g);\n\
                     #define form_free_control(g) ns_auswahl_aufgeben(g)\n\
                     static bool\nbox_select(dom_node *n,\n",
                ),
                ("static bool box_textarea(dom_node *n,\n", "#undef form_free_control\nstatic bool box_textarea(dom_node *n,\n"),
                (
                    "\t/* get image URL */\n\terr = dom_element_get_attribute(n, corestring_dom_src, &s);\n\tif (err != DOM_NO_ERR || s == NULL)\n",
                    "\t/* get image URL */\n\ts = ns_bildadresse(n);\n\tif (s == NULL)\n",
                ),
                (
                    "\t/* start fetch */\n\tbox->flags |= IS_REPLACED;\n\tok = html_fetch_object(content, url, box, image_types, false);\n\tnsurl_unref(url);\n",
                    "\t/* start fetch */\n\
                     \t/* ESP32-OS (Y1): bei knappem Heap und bei loading=\"lazy\" erst nahe\n\
                     \t * der Sicht holen, die Seite lädt weiter */\n\
                     \tbox->flags |= IS_REPLACED;\n\
                     \tif (ns_spaet_attribut(n) || ns_bild_speicher_knapp(content))\n\
                     \t\tok = ns_spaet_merken(content, box, url, image_types);\n\
                     \telse\n\
                     \t\tok = html_fetch_object(content, url, box, image_types, false);\n\
                     \tnsurl_unref(url);\n",
                ),
            ],
        ),
        "dom_event.c" => kopie_mit(
            q,
            ziel,
            &rel,
            &name,
            &[
                (
                    "#include \"html/dom_event.h\"\n",
                    "#include \"html/dom_event.h\"\n\
                     /* ESP32-OS (Y1): c/spaet.c */\n\
                     bool ns_bild_speicher_knapp(html_content *c);\n\
                     bool ns_spaet_attribut(dom_node *n);\n",
                ),
                (
                    "\t/* Speculatively fetch the image */\n",
                    "\t/* ESP32-OS (Y1): nicht für loading=\"lazy\" (holt c/spaet.c nahe der\n\
                     \t * Sicht) und nicht bei knappem Heap */\n\
                     \tif (ns_spaet_attribut(node) || ns_bild_speicher_knapp(htmlc)) {\n\
                     \t\tnsurl_unref(url);\n\
                     \t\treturn true;\n\
                     \t}\n\n\
                     \t/* Speculatively fetch the image */\n",
                ),
            ],
        ),
        // Rand mit Deckkraft (c/ecken.c)
        "redraw_border.c" => kopie_mit(
            q,
            ziel,
            &rel,
            &name,
            &[(
                "#include \"html/private.h\"\n",
                "#include \"html/private.h\"\n\
                 #undef nscss_color_to_ns\n\
                 #define nscss_color_to_ns ns_rand_farbe\n\
                 colour ns_rand_farbe(css_color c);\n",
            )],
        ),
        "redraw.c" => kopie_mit(
            q,
            ziel,
            &rel,
            &name,
            &[
                // Markierter Text: weiss auf Blau wie im System (sonst ein
                // Balken in der Farbe des Textes, meist schwarz)
                ("			pstyle_fill_hback.fill_colour = fstyle->foreground;\n", "			pstyle_fill_hback.fill_colour = 0xEB6310; /* BGR */\n"),
                // K261: Text auf der Grundlinie der Schrift (c/ecken.c)
                (
                    "					     &plot_fstyle,\n					     x,\n					     y + (int)(height * 0.75 * scale),\n",
                    "					     &plot_fstyle,\n					     x,\n					     y + (int)(ns_grundlinie(fstyle, height) * scale),\n",
                ),
                (
                    "					     &fstyle_hback,\n					     x,\n					     y + (int)(height * 0.75 * scale),\n",
                    "					     &fstyle_hback,\n					     x,\n					     y + (int)(ns_grundlinie(fstyle, height) * scale),\n",
                ),
                (
                    "							      x,\n							      y + (int)(height * 0.75 * scale),\n",
                    "							      x,\n							      y + (int)(ns_grundlinie(fstyle, height) * scale),\n",
                ),
                (
                    "				      y + (int) (height * 0.75 * scale),\n",
                    "				      y + (int)(ns_grundlinie(fstyle, height) * scale),\n",
                ),
                (
                    "	res = ctx->plot->text(ctx, &fstyle, x, y + height * 0.75, text, length);\n",
                    "	res = ctx->plot->text(ctx, &fstyle, x, y + ns_grundlinie(&fstyle, height), text, length);\n",
                ),
                (
                    "\n		rect.y0 = (y + c->y + c->height * ratio) * scale;\n",
                    "\n		rect.y0 = (y + c->y + ns_strich(c, ratio)) * scale;\n",
                ),
                (
                    "\n		rect.y1 = (y + c->y + c->height * ratio) * scale;\n",
                    "\n		rect.y1 = (y + c->y + ns_strich(c, ratio)) * scale;\n",
                ),
                (
                    "\n			rect.y0 = (y + c->y + c->height * ratio) * scale;\n",
                    "\n			rect.y0 = (y + c->y + ns_strich(c, ratio)) * scale;\n",
                ),
                (
                    "\n			rect.y1 = (y + c->y + c->height * ratio) * scale;\n",
                    "\n			rect.y1 = (y + c->y + ns_strich(c, ratio)) * scale;\n",
                ),
                (
                    "#include \"html/layout.h\"\n",
                    "#include \"html/layout.h\"\n\
                     /* ESP32-OS (Y1): c/spaet.c */\n\
                     void ns_spaet_pruefen(html_content *c, const struct content_redraw_data *data, const struct rect *clip);\n\
                     /* ESP32-OS (Y3): c/ecken.c */\n\
                     int ns_ecken_ueberstand(const struct box *box, const css_unit_ctx *u, float scale);\n\
                     float ns_grundlinie(const plot_font_style_t *f, int hoehe);\n\
                     float ns_grundlinie_stil(const css_computed_style *s, int hoehe);\n\
                     float ns_strich(const struct box *b, float anteil);\n\
                     void ns_ecken_schatten(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale,\n\
                     \t\t\t int x0, int y0, int x1, int y1, const struct rect *clip, const struct rect *r);\n\
                     struct ns_ecken;\n\
                     struct ns_ecken *ns_ecken_merken(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale,\n\
                     \t\t\t int x0, int y0, int x1, int y1, colour hinter);\n\
                     void ns_ecken_weg(struct ns_ecken **e);\n\
                     /* ESP32-OS: c/formular.c */\n\
                     void ns_platzhalter(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale,\n\
                     \t\t    int x, int y, const struct rect *clip, colour hinter);\n\
                     void ns_haken(const struct redraw_context *ctx, const struct box *box, int x, int y, int b, int h);\n\
                     void ns_auswahl_pfeil(const struct redraw_context *ctx, const struct box *box, int x, int y);\n\
                     void ns_ecken_runden(const struct redraw_context *ctx, struct ns_ecken *e, int bo, int br, int bu, int bl);\n\
                     extern colour ns_rand_hinter;\n\
                     colour ns_rand_farbe(css_color c);\n\
                     nserror ns_flaeche(const struct redraw_context *ctx, const struct rect *r, css_color c);\n\
                     /* c/svg.c */\n\
                     extern css_color ns_maske, ns_maske_hier;\n\
                     int ns_umkehren; /* c/css_vorbereitung.c: 4 = Bilder umkehren (Merkmal beim Zeichnen) */\n\
                     /* Kehrt die Seite sich selbst um (`html { filter: invert(1) }`, die übliche\n\
                     \x20* Regel für dunkle Seiten; hier bleibt sie hell), sind Bilder richtig, wie sie sind */\n\
                     static bool ns_seite_umgekehrt(const html_content *html)\n\
                     {\n\
                     \tconst struct box *b = html->layout;\n\
                     \tint32_t f = 0;\n\
                     \tfor (int i = 0; i < 2 && b != NULL; i++, b = b->children)\n\
                     \t\tif (b->style != NULL && css_computed_widows(b->style, &f) == CSS_WIDOWS_SET && f == 99)\n\
                     \t\t\treturn true;\n\
                     \treturn false;\n\
                     }\n\
                     bool ns_maske_an(const css_computed_style *s, css_color *c);\n\
                     int ns_schwebt_durchsichtig(const css_computed_style *s);\n\
                     bool ns_bild_einpassen(struct hlcache_handle *bild, const css_computed_style *s, const css_unit_ctx *u, int *b, int *h);\n",
                ),
                // `z-index` ab 1 (ns_ebene() in c/raster.c): wartet, bis der Rest
                // seiner Ebene gezeichnet ist, und liegt so darüber
                (
                    "static bool html_redraw_box_children(const html_content *html, struct box *box,\n",
                    "int ns_ebene(const struct box *b);\n\
                     struct ns_spaeter { struct ns_spaeter *weiter; struct box *box; int x, y, z; struct rect clip; colour grund; };\n\
                     static struct ns_spaeter **ns_offen;\n\
                     static const struct box *ns_dran;\n\
                     static bool ns_spaeter(struct box *box, int x, int y, const struct rect *clip, colour grund)\n\
                     {\n\
                     \tstruct ns_spaeter *e, **p = ns_offen;\n\
                     \tconst int z = ns_ebene(box);\n\
                     \tif (z <= 0 || p == NULL || box == ns_dran || (e = malloc(sizeof *e)) == NULL)\n\
                     \t\treturn false;\n\
                     \twhile (*p != NULL && (*p)->z <= z)\n\
                     \t\tp = &(*p)->weiter;\n\
                     \t*e = (struct ns_spaeter){ *p, box, x, y, z, *clip, grund };\n\
                     \t*p = e;\n\
                     \treturn true;\n\
                     }\n\n\
                     static bool ns_kinder(const html_content *html, struct box *box, int x_parent, int y_parent,\n\
                     \t\tconst struct rect *clip, float scale, colour current_background_color, const struct redraw_context *ctx);\n\
                     static bool html_redraw_box_children(const html_content *html, struct box *box, int x_parent, int y_parent,\n\
                     \t\tconst struct rect *clip, float scale, colour current_background_color, const struct redraw_context *ctx)\n\
                     {\n\
                     \tstruct ns_spaeter *liste = NULL, **aussen = ns_offen, *e;\n\
                     \tbool gut;\n\
                     \tif (ns_ebene(box) >= 0)\n\
                     \t\tns_offen = &liste;\n\
                     \tgut = ns_kinder(html, box, x_parent, y_parent, clip, scale, current_background_color, ctx);\n\
                     \twhile ((e = liste) != NULL) {\n\
                     \t\tliste = e->weiter;\n\
                     \t\tns_dran = e->box;\n\
                     \t\tgut = gut && html_redraw_box(html, e->box, e->x, e->y, &e->clip, scale, e->grund, ctx);\n\
                     \t\tns_dran = NULL;\n\
                     \t\tfree(e);\n\
                     \t}\n\
                     \tns_offen = aussen;\n\
                     \treturn gut;\n\
                     }\n\n\
                     static bool ns_kinder(const html_content *html, struct box *box,\n",
                ),
                (
                    "\t/*if the rectangle is under the page bottom but it can fit in a page,\n",
                    "\tif (ns_spaeter(box, x_parent, y_parent, clip, current_background_color))\n\t\treturn true;\n\n\
                     \t/*if the rectangle is under the page bottom but it can fit in a page,\n",
                ),
                // `filter: invert()` (c/css_vorbereitung.c)
                (
                    "\tif (box->style != NULL) {\n\t\toverflow_x = css_computed_overflow_x(box->style);\n",
                    "\tif (box->style != NULL) {\n\t\tint32_t filter = 0;\n\t\tns_umkehren = css_computed_widows(box->style, &filter) == CSS_WIDOWS_SET && filter == 99 && !ns_seite_umgekehrt(html) ? 4 : 0;\n\t\toverflow_x = css_computed_overflow_x(box->style);\n",
                ),
                (
                    "\t\t\t\tdata->scale, pstyle_fill_bg.fill_colour, ctx);\n\t}\n",
                    "\t\t\t\tdata->scale, pstyle_fill_bg.fill_colour, ctx);\n\t\tns_umkehren = 0;\n\t}\n",
                ),
                // `opacity: 0` an einem Kasten, der über der Seite liegt: Schleier
                // vor einem Menü, Sprechblase, übrige Bilder einer Folge. Was im
                // Fluss steht, blendet oft erst ein Skript ein, das es hier nicht
                // gibt; es bleibt zu sehen.
                (
                    "\n\t/* avoid trivial FP maths */\n\tif (scale == 1.0) {\n\t\tx = x_parent + box->x;\n",
                    "\n\tif (box->style != NULL && box->gadget == NULL && ns_schwebt_durchsichtig(box->style) == 0)\n\t\treturn true;\n\n\t/* avoid trivial FP maths */\n\tif (scale == 1.0) {\n\t\tx = x_parent + box->x;\n",
                ),
                // Symbole als Maske (`mask`)
                (
                    "\t\tcss_computed_background_color(background->style, &bgcol);\n",
                    "\t\tcss_computed_background_color(background->style, &bgcol);\n\t\tplot_content &= ns_maske_an(background->style, &bgcol);\n",
                ),
                (
                    "\tcss_computed_background_color(box->style, &bgcol);\n",
                    "\tcss_computed_background_color(box->style, &bgcol);\n\tplot_content &= ns_maske_an(box->style, &bgcol);\n",
                ),
                (
                    "\t\t\t\tcontent_redraw(background->background,\n\t\t\t\t\t\t&bg_data, &r, ctx);\n",
                    "\t\t\t\tns_maske = ns_maske_hier;\n\t\t\t\tcontent_redraw(background->background,\n\t\t\t\t\t\t&bg_data, &r, ctx);\n\t\t\t\tns_maske = 0;\n",
                ),
                (
                    "\t\t\tcontent_redraw(box->background, &bg_data, &r, ctx);\n",
                    "\t\t\tns_maske = ns_maske_hier;\n\t\t\tcontent_redraw(box->background, &bg_data, &r, ctx);\n\t\t\tns_maske = 0;\n",
                ),
                // Farben mit Deckkraft: Flächen durchscheinend, Schrift gemischt
                (
                    "\t\t\t*background_colour = nscss_color_to_ns(bgcol);\n\t\t\tpstyle_fill_bg.fill_colour = *background_colour;\n\t\t\tif (plot_colour) {\n\t\t\t\tres = ctx->plot->rectangle(ctx, &pstyle_fill_bg, &r);\n",
                    "\t\t\tns_rand_hinter = *background_colour;\n\t\t\t*background_colour = ns_rand_farbe(bgcol);\n\t\t\tif (plot_colour) {\n\t\t\t\tres = ns_flaeche(ctx, &r, bgcol);\n",
                ),
                (
                    "\t\t*background_colour = nscss_color_to_ns(bgcol);\n\t\tpstyle_fill_bg.fill_colour = *background_colour;\n\n\t\tif (plot_colour) {\n\t\t\tres = ctx->plot->rectangle(ctx, &pstyle_fill_bg, &r);\n",
                    "\t\tns_rand_hinter = *background_colour;\n\t\t*background_colour = ns_rand_farbe(bgcol);\n\n\t\tif (plot_colour) {\n\t\t\tres = ns_flaeche(ctx, &r, bgcol);\n",
                ),
                (
                    "\tfstyle.background = current_background_color;\n",
                    "\tfstyle.background = ns_rand_hinter = current_background_color;\n\tcss_color ns_farbe;\n\tcss_computed_color(box->style, &ns_farbe);\n\tfstyle.foreground = ns_rand_farbe(ns_farbe);\n",
                ),
                // Hintergrund: `background-size`
                ("\tint width, height;\n\tcss_fixed hpos = 0, vpos = 0;\n", "\tint width, height, ns_b = 0, ns_h = 0;\n\tcss_fixed hpos = 0, vpos = 0;\n"),
                ("\t\t/* handle background-repeat */\n\t\tswitch (css_computed_background_repeat(background->style)) {\n", "\t\tns_b = width;\n\t\tns_h = height;\n\t\tplot_content = ns_bild_einpassen(background->background, background->style, unit_len_ctx, &ns_b, &ns_h);\n\t\t/* handle background-repeat */\n\t\tswitch (css_computed_background_repeat(background->style)) {\n"),
                ("\t\t\tplot_colour = !content_get_opaque(background->background);\n", "\t\t\tplot_colour = !plot_content || !content_get_opaque(background->background);\n"),
                ("\t\t\tplot_colour = !content_get_opaque(box->background);\n", "\t\t\tplot_colour = !plot_content || !content_get_opaque(box->background);\n"),
                ("\t\t\tx += (width -\n\t\t\t\tcontent_get_width(background->background)) *\n", "\t\t\tx += (width - ns_b) *\n"),
                ("\t\t\ty += (height -\n\t\t\t\tcontent_get_height(background->background)) *\n", "\t\t\ty += (height - ns_h) *\n"),
                (
                    "\tif (plot_content) {\n\t\t/* handle background-repeat */\n\t\tswitch (css_computed_background_repeat(box->style)) {\n",
                    "\tint width = b.x1 - b.x0, height = b.y1 - b.y0;\n\n\tif (plot_content) {\n\t\tplot_content = ns_bild_einpassen(box->background, box->style, unit_len_ctx, &width, &height);\n\t\t/* handle background-repeat */\n\t\tswitch (css_computed_background_repeat(box->style)) {\n",
                ),
                ("\t\t\t\t\tcontent_get_width(box->background) *\n", "\t\t\t\t\twidth *\n"),
                ("\t\t\t\t\tcontent_get_height(box->background) *\n", "\t\t\t\t\theight *\n"),
                ("\t\tint width = content_get_width(box->background);\n\t\tint height = content_get_height(box->background);\n\n", ""),
                ("\t\t\twidth = content_get_width(background->background);\n\t\t\theight = content_get_height(background->background);\n", "\t\t\twidth = ns_b;\n\t\t\theight = ns_h;\n"),
                (
                    "\t\ttextarea_redraw(box->gadget->data.text.ta, x, y,\n\t\t\t\tcurrent_background_color, scale, &r, ctx);\n",
                    "\t\ttextarea_redraw(box->gadget->data.text.ta, x, y,\n\t\t\t\tcurrent_background_color, scale, &r, ctx);\n\
                     \t\tns_platzhalter(ctx, box, &html->unit_len_ctx, scale, x, y, &r, current_background_color);\n",
                ),
                (
                    // Bild ohne Speicher: ein blasser Kasten statt eines roten mit
                    // Zeichen, kleine Symbole gar nicht
                    "\t\t\t/* Show image fail */\n\
                     \t\t\t/* Unicode (U+FFFC) 'OBJECT REPLACEMENT CHARACTER' */\n\
                     \t\t\tconst char *obj = \"\\xef\\xbf\\xbc\";\n\
                     \t\t\tint obj_width;\n\
                     \t\t\tint obj_x = x + padding_left;\n\
                     \t\t\tnserror res;\n\
                     \n\
                     \t\t\trect.x0 = x + padding_left;\n\
                     \t\t\trect.y0 = y + padding_top;\n\
                     \t\t\trect.x1 = x + padding_left + width - 1;\n\
                     \t\t\trect.y1 = y + padding_top + height - 1;\n\
                     \t\t\tres = ctx->plot->rectangle(ctx, plot_style_broken_object, &rect);\n\
                     \t\t\tif (res != NSERROR_OK) {\n\
                     \t\t\t\treturn false;\n\
                     \t\t\t}\n\
                     \n\
                     \t\t\tres = guit->layout->width(plot_fstyle_broken_object,\n\
                     \t\t\t\t\t\t  obj,\n\
                     \t\t\t\t\t\t  sizeof(obj) - 1,\n\
                     \t\t\t\t\t\t  &obj_width);\n\
                     \t\t\tif (res != NSERROR_OK) {\n\
                     \t\t\t\tobj_x += 1;\n\
                     \t\t\t} else {\n\
                     \t\t\t\tobj_x += width / 2 - obj_width / 2;\n\
                     \t\t\t}\n\
                     \n\
                     \t\t\tif (ctx->plot->text(ctx,\n\
                     \t\t\t\t\t    plot_fstyle_broken_object,\n\
                     \t\t\t\t\t    obj_x, y + padding_top + (int)(height * 0.75),\n\
                     \t\t\t\t\t    obj, sizeof(obj) - 1) != NSERROR_OK)\n\
                     \t\t\t\treturn false;\n",
                    "\t\t\trect.x0 = x + padding_left;\n\t\t\trect.y0 = y + padding_top;\n\t\t\trect.x1 = rect.x0 + width;\n\t\t\trect.y1 = rect.y0 + height;\n\t\t\tif (width >= 40 && height >= 40)\n\t\t\t\tns_flaeche(ctx, &rect, 0x18808080);\n",
                ),
                (
                    // H6: Die Seite entsteht beim Rollen in Streifen; was über
                    // seine Box hinausragt, fehlte im Streifen daneben
                    "\t/* return if the rectangle is completely outside the clip rectangle */\n\tif (clip->y1 < r.y0 || r.y1 < clip->y0 ||\n\t\t\tclip->x1 < r.x0 || r.x1 < clip->x0)\n\t\treturn true;\n",
                    "\t/* return if the rectangle is completely outside the clip rectangle */\n\
                     \tif (clip->y1 < r.y0 || r.y1 < clip->y0 ||\n\
                     \t\t\tclip->x1 < r.x0 || r.x1 < clip->x0) {\n\
                     \t\t/* ESP32-OS (H6): Schatten und Unterlängen ragen über die Box\n\
                     \t\t * hinaus. Kästen beschneiden ihren Inhalt auf sich, von\n\
                     \t\t * ihnen kommt höchstens der eigene Schatten herein. */\n\
                     \t\tint ns_rand = ns_ecken_ueberstand(box, &html->unit_len_ctx, scale);\n\
                     \t\tif (clip->y1 + ns_rand < r.y0 || r.y1 + ns_rand < clip->y0 ||\n\
                     \t\t    clip->x1 + ns_rand < r.x0 || r.x1 + ns_rand < clip->x0)\n\
                     \t\t\treturn true;\n\
                     \t\tif (box->type == BOX_BLOCK || box->type == BOX_INLINE_BLOCK ||\n\
                     \t\t    box->type == BOX_TABLE_CELL || box->object) {\n\
                     \t\t\tif (box->style && box->type != BOX_TEXT && box->type != BOX_INLINE &&\n\
                     \t\t\t    css_computed_visibility(box->style) != CSS_VISIBILITY_HIDDEN)\n\
                     \t\t\t\tns_ecken_schatten(ctx, box, &html->unit_len_ctx, scale,\n\
                     \t\t\t\t\tx - border_left, y - border_top, x + padding_width + border_right,\n\
                     \t\t\t\t\ty + padding_height + border_bottom, clip, clip);\n\
                     \t\t\treturn true;\n\
                     \t\t}\n\
                     \t}\n",
                ),
                (
                    "\t} else {\n\t\tif (!html_redraw_box_children(html, box, x_parent, y_parent, &r,\n\t\t\t\tscale, current_background_color, ctx))\n\t\t\treturn false;\n\t}\n",
                    "\t} else {\n\t\tif (!html_redraw_box_children(html, box, x_parent, y_parent, &r,\n\t\t\t\tscale, current_background_color, ctx))\n\t\t\treturn false;\n\
                     \t\tif (box->gadget && box->gadget->type == GADGET_SELECT)\n\
                     \t\t\tns_auswahl_pfeil(ctx, box, x + padding_width, y + padding_height / 2);\n\t}\n",
                ),
                (
                    "\t/* if visibility is hidden render children only */\n",
                    "\t/* ESP32-OS: durchsichtiges Bedienteil – die Seite zeichnet einen\n\
                     \t * Ersatz dafür */\n\
                     \tcss_fixed ns_deckung;\n\
                     \tif (box->gadget && box->style && css_computed_opacity(box->style, &ns_deckung) == CSS_OPACITY_SET && ns_deckung == 0) {\n\
                     \t\tns_haken(ctx, box, x + padding_left, y + padding_top, width, height);\n\
                     \t\treturn true;\n\
                     \t}\n\n\
                     \t/* if visibility is hidden render children only */\n",
                ),
                (
                    // Y3: Schatten vor dem Hintergrund
                    "\t/* background colour and image for block level content and replaced\n\t * inlines */\n\n\tbg_box = html_redraw_find_bg_box(box);\n",
                    "\t/* ESP32-OS (Y3): Schatten neben der Box, und was hinter ihren\n\
                     \t * runden Ecken liegt (c/ecken.c) */\n\
                     \tstruct ns_ecken *ns_e __attribute__((cleanup(ns_ecken_weg))) = NULL;\n\
                     \tconst struct rect ns_r = r;\n\
                     \tif (box->style && box->type != BOX_TEXT && box->type != BOX_INLINE &&\n\
                     \t    box->type != BOX_INLINE_END && box->type != BOX_BR)\n\
                     \t\tns_ecken_schatten(ctx, box, &html->unit_len_ctx, scale,\n\
                     \t\t\tx - border_left, y - border_top, x + padding_width + border_right,\n\
                     \t\t\ty + padding_height + border_bottom, clip, &r);\n\
                     \tif (box->style && (box->type == BOX_BLOCK || box->type == BOX_INLINE_BLOCK ||\n\
                     \t    box->type == BOX_TABLE_CELL || box->type == BOX_FLEX || box->type == BOX_INLINE_FLEX ||\n\
                     \t    box->object || box->gadget))\n\
                     \t\tns_e = ns_ecken_merken(ctx, box, &html->unit_len_ctx, scale, x - border_left, y - border_top,\n\
                     \t\t\tx + padding_width + border_right, y + padding_height + border_bottom, current_background_color);\n\n\
                     \t/* background colour and image for block level content and replaced\n\t * inlines */\n\n\tbg_box = html_redraw_find_bg_box(box);\n",
                ),
                (
                    // Y3: Ecken nach dem Rahmen
                    "\t\tif (!html_redraw_borders(box, x_parent, y_parent,\n\t\t\t\tpadding_width, padding_height, &r,\n\t\t\t\tscale, ctx))\n\t\t\treturn false;\n\t}\n",
                    "\t\tns_rand_hinter = current_background_color;\n\
                     \t\tif (!html_redraw_borders(box, x_parent, y_parent,\n\t\t\t\tpadding_width, padding_height, &r,\n\t\t\t\tscale, ctx))\n\t\t\treturn false;\n\t}\n\n\
                     \t/* ESP32-OS (Y3): abgerundete Ecken (c/ecken.c) */\n\
                     \tns_ecken_runden(ctx, ns_e, border_top, border_right, border_bottom, border_left);\n",
                ),
                // … und wo ein Bild oder beschnittener Inhalt bis in sie reicht,
                // danach noch einmal
                (
                    "\t/* list marker */\n\tif (box->list_marker) {\n",
                    "\t/* ESP32-OS: Bilder und beschnittener Inhalt reichen in die Ecken */\n\
                     \tif (ns_e != NULL &&\n\
                     \t    (box->object || box->iframe || (box->type != BOX_INLINE &&\n\
                     \t     (overflow_x != CSS_OVERFLOW_VISIBLE || overflow_y != CSS_OVERFLOW_VISIBLE)))) {\n\
                     \t\tif (ctx->plot->clip(ctx, &ns_r) != NSERROR_OK)\n\
                     \t\t\treturn false;\n\
                     \t\tns_ecken_runden(ctx, ns_e, border_top, border_right, border_bottom, border_left);\n\
                     \t}\n\n\
                     \t/* list marker */\n\tif (box->list_marker) {\n",
                ),
                // Dasselbe für Textstücke mit Hintergrund, solange sie in
                // einer Zeile bleiben
                (
                    "\t\t/* plot background and borders for last rectangle of\n\t\t * the inline */\n",
                    "\t\tif (first) {\n\
                     \t\t\tns_ecken_schatten(ctx, box, &html->unit_len_ctx, scale, b.x0, b.y0, b.x1, b.y1, clip, &r);\n\
                     \t\t\tns_e = ns_ecken_merken(ctx, box, &html->unit_len_ctx, scale, b.x0, b.y0, b.x1, b.y1, current_background_color);\n\
                     \t\t}\n\
                     \t\t/* plot background and borders for last rectangle of\n\t\t * the inline */\n",
                ),
                (
                    "\t\tif (!html_redraw_inline_borders(box, b, &r, scale, first, true,\n\t\t\t\tctx))\n\t\t\treturn false;\n",
                    "\t\tif (!html_redraw_inline_borders(box, b, &r, scale, first, true,\n\t\t\t\tctx))\n\t\t\treturn false;\n\
                     \t\tns_ecken_runden(ctx, ns_e, border_top, border_right, border_bottom, border_left);\n",
                ),
                (
                    "\tplot_fstyle.size *= scale;\n",
                    "\tplot_fstyle.size *= scale;\n\tif (scale != 1.0) {\n\t\t/* c/aussehen.c: so breit, wie umbrochen */\n\t\textern float ns_schrift_zoom;\n\
                     \t\tns_schrift_zoom = scale;\n\t\tplot_fstyle.flags |= 64; /* NS_FONTF_ZOOM */\n\t}\n",
                ),
                (
                    "static bool html_redraw_text_box(const html_content *html, struct box *box,\n",
                    "/* ESP32-OS, `text-overflow: ellipsis` (c/css_vorbereitung.c legt es als\n\
                     \x20* `unicode-bidi` ab): Was nicht in den Kasten passt, endet mit „…“. Liefert,\n\
                     \x20* wie viel vom Text noch zu zeichnen ist. */\n\
                     static size_t ns_auslassung(const struct box *box, const plot_font_style_t *schrift, int x, int y, float scale, const struct redraw_context *ctx)\n\
                     {\n\
                     \tstatic const char punkte[] = \"\\342\\200\\246\";\n\
                     \tconst struct box *b = box->parent != NULL && box->parent->type == BOX_INLINE_CONTAINER ? box->parent->parent : NULL;\n\
                     \tplot_font_style_t f = *schrift;\n\
                     \tint platz, ziel, breite = 0, px = 0;\n\
                     \tsize_t n = 0;\n\
                     \tif (b == NULL || b->style == NULL || css_computed_unicode_bidi(b->style) != CSS_UNICODE_BIDI_EMBED ||\n\
                     \t    css_computed_overflow_x(b->style) == CSS_OVERFLOW_VISIBLE || box->x + box->width <= b->width)\n\
                     \t\treturn box->length;\n\
                     \tplatz = b->width - box->x;\n\
                     \tif (platz <= 0)\n\
                     \t\treturn 0;\n\
                     \tguit->layout->width(schrift, punkte, 3, &breite);\n\
                     \tplatz = max(platz - breite, 0);\n\
                     \t/* position() liefert das nächste Zeichen, auch eines dahinter */\n\
                     \tfor (ziel = platz; ziel > 0; ziel -= 3) {\n\
                     \t\tguit->layout->position(schrift, box->text, box->length, ziel, &n, &px);\n\
                     \t\tif (px <= platz)\n\
                     \t\t\tbreak;\n\
                     \t\tn = 0;\n\
                     \t\tpx = 0;\n\
                     \t}\n\
                     \tf.size *= scale;\n\
                     \tctx->plot->text(ctx, &f, x + (int)(px * scale), y + (int)(ns_grundlinie_stil(box->style, box->height) * scale), punkte, 3);\n\
                     \treturn n;\n\
                     }\n\
                     \n\
                     static bool html_redraw_text_box(const html_content *html, struct box *box,\n",
                ),
                (
                    "\tif (!text_redraw(box->text,\n\t\t\t box->length,\n\t\t\t box->byte_offset,\n\t\t\t box->space,\n",
                    "\tconst size_t ns_laenge = ns_auslassung(box, &fstyle, x, y, scale, ctx);\n\
                     \tif (!text_redraw(box->text,\n\
                     \t\t\t ns_laenge,\n\
                     \t\t\t box->byte_offset,\n\
                     \t\t\t ns_laenge == box->length ? box->space : 0,\n",
                ),
                (
                    "\t/* backgrounds and borders for non-replaced inlines */\n",
                    "\tns_rand_hinter = current_background_color;\n\n\
                     \t/* backgrounds and borders for non-replaced inlines */\n",
                ),
                (
                    "\tbox = html->layout;\n\tassert(box);\n\n\t/* The select menu needs special treating",
                    "\tbox = html->layout;\n\tassert(box);\n\n\
                     \t/* ESP32-OS (Y1): späte Bilder nahe der Sicht holen */\n\
                     \tns_spaet_pruefen(html, data, clip);\n\n\
                     \t/* The select menu needs special treating",
                ),
            ],
        ),
        _ => kopie_mit(
            q,
            ziel,
            &rel,
            &name,
            &[
                (
                    "#include \"html/object.h\"\n",
                    "#include \"html/object.h\"\n\
                     /* ESP32-OS (Y1): c/spaet.c */\n\
                     void ns_spaet_umbruch(html_content *c, uint64_t ms);\n\
                     void ns_spaet_vergessen(html_content *c);\n",
                ),
                (
                    "\t\t\t\t\t  c->base.available_width,\n\t\t\t\t\t  c->base.available_height);\n\t\t}\n",
                    "\t\t\t\t\t  c->base.available_width,\n\t\t\t\t\t  c->base.available_height);\n\
                     \t\t} else if (c->base.status == CONTENT_STATUS_DONE) {\n\
                     \t\t\tns_spaet_umbruch(c, c->base.reformat_time - ms_now);\n\
                     \t\t}\n",
                ),
                (
                    "nserror html_object_free_objects(html_content *html)\n{\n",
                    "nserror html_object_free_objects(html_content *html)\n{\n\
                     \t/* ESP32-OS (Y1): gemerkte späte Bilder der Seite vergessen */\n\
                     \tns_spaet_vergessen(html);\n",
                ),
                (
                    "\tbox->object = object;\n\n\t/* Normalise",
                    "\tbox->object = object;\n\
                     \t/* ESP32-OS: Ersatztext weg (ns_ersatztext) */\n\
                     \tif (box->flags & IS_REPLACED)\n\
                     \t\tbox->children = box->last = NULL;\n\n\t/* Normalise",
                ),
            ],
        ),
    }
}

fn llcache_kopie(q: &Path, ziel: &Path) -> PathBuf {
    let quelle = q.join("netsurf/content/llcache.c");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).expect("llcache.c").replace("\r\n", "\n");
    for (alt, neu) in [
        // K270: Nur Seiten verlangen HTML (Accept, c/abruf.c)
        (
            "\tres = fetch_start(object->url,\n",
            "\textern bool ns_abruf_seite;\n\
             \tns_abruf_seite = (object->fetch.flags & LLCACHE_RETRIEVE_VERIFIABLE) != 0;\n\
             \tres = fetch_start(object->url,\n",
        ),
        // K267: Reicht der Speicher für die Datei nicht, erfährt es die Seite
        // (sonst „Lädt …“ für immer, edition.cnn.com)
            (
                "			object->fetch.state = LLCACHE_FETCH_COMPLETE;\n		}\n	}\n\n	/* There may be users which are not caught up so schedule ourselves */\n",
                "			object->fetch.state = LLCACHE_FETCH_COMPLETE;\n		}\n		if (error == NSERROR_NOMEM && msg->type == FETCH_DATA) {\n			event.type = LLCACHE_EVENT_ERROR;\n			event.data.error.code = NSERROR_NOMEM;\n			event.data.error.msg = messages_get(\"NoMemory\");\n			(void) llcache_send_event_to_users(object, &event);\n		}\n	}\n\n	/* There may be users which are not caught up so schedule ourselves */\n",
            ),
        // Hinter dem Text steht immer ein Nullbyte: QuickJS liest Skripte so
        // ohne Abschrift (js_exec)
        (
            "\t\ttemp = realloc(object->source_data,\n\t\t\t\tobject->source_len);\n",
            "\t\ttemp = realloc(object->source_data, object->source_len + (object->source_len > 0));\n",
        ),
        (
            "\t\t\tobject->source_data = temp;\n\t\t\tobject->source_alloc = object->source_len;\n\t\t}\n\n\t\tllcache_object_cache_update(object);\n",
            "\t\t\tobject->source_data = temp;\n\t\t\tobject->source_alloc = object->source_len + (object->source_len > 0);\n\t\t}\n\
             \t\tif (object->source_len > 0)\n\t\t\tobject->source_data[object->source_len] = 0;\n\n\t\tllcache_object_cache_update(object);\n",
        ),
        (
            "\t\tnewobj->source_data = malloc(newobj->source_alloc);\n",
            "\t\tnewobj->source_data = calloc(1, ++newobj->source_alloc);\n",
        ),
        (
            // c/abruf.c: nur ein Teil kam an – anzeigen, aber nicht aufheben
            "\t\tobject->fetch.state = LLCACHE_FETCH_HEADERS;\n\n",
            "\t\tif (msg->data.header_or_data.len == 0) {\n\
             \t\t\tllcache_invalidate_cache_control_data(object);\n\
             \t\t\tbreak;\n\
             \t\t}\n\
             \t\tobject->fetch.state = LLCACHE_FETCH_HEADERS;\n\n",
        ),
        (
            "\nvoid llcache_clean(bool purge)\n{\n",
            "\n/* ESP32-OS (B3): Messwerte des letzten Aufräumens (Board-Log\n \
             * „ns_takt“ bzw. Tests lesen sie über ns_llcache_stand) */\n\
             static uint32_t ns_cache_groesse, ns_cache_grenze, ns_cache_frei;\n\
             void ns_llcache_stand(uint32_t *groesse, uint32_t *grenze, uint32_t *frei)\n{\n\
             \t*groesse = ns_cache_groesse;\n\t*grenze = ns_cache_grenze;\n\t*frei = ns_cache_frei;\n}\n\n\
             /* ESP32-OS (B7): HTTP-Status für fetch/XHR (beim Abruf im Objekt\n \
             * festgehalten, siehe llcache_fetch_callback; 0 = unbekannt) */\n\
             long ns_llcache_http_code(const llcache_handle *h)\n{\n\
             \treturn (h != NULL && h->object != NULL) ? h->object->ns_http_code : 0;\n}\n\n\
             /* ESP32-OS: Die Seite lädt ohne JavaScript neu (c/ohne_js.c): Skripte, die\n \
             * niemand mehr braucht, geben ihren Platz gleich her, nicht erst später */\n\
             static void ns_skripte_raeumen(llcache_object **liste)\n{\n\
             \tllcache_object *o, *n;\n\n\
             \tfor (o = *liste; o != NULL; o = n) {\n\
             \t\tbool js = false;\n\n\
             \t\tn = o->next;\n\
             \t\tif (o->users != NULL || o->candidate_count > 0 || o->fetch.fetch != NULL || o->store_state == LLCACHE_STATE_DISC)\n\
             \t\t\tcontinue;\n\
             \t\tfor (size_t i = 0; i < o->num_headers && !js; i++)\n\
             \t\t\tjs = strcasecmp(o->headers[i].name, \"Content-Type\") == 0 && strcasestr(o->headers[i].value, \"javascript\") != NULL;\n\
             \t\tif (js) {\n\
             \t\t\tllcache_object_remove_from_list(o, liste);\n\
             \t\t\tllcache_object_destroy(o);\n\
             \t\t}\n\t}\n}\n\n\
             void ns_llcache_skripte_weg(void);\n\
             void ns_llcache_skripte_weg(void)\n{\n\
             \tns_skripte_raeumen(&llcache->cached_objects);\n\
             \tns_skripte_raeumen(&llcache->uncached_objects);\n}\n\n\
             void llcache_clean(bool purge)\n{\n",
        ),
        (
            "\tNSLOG(llcache, DEBUG, \"Size: %\"PRIu32\" (limit: %\"PRIu32\")\", llcache_size, limit);\n}\n",
            "\tNSLOG(llcache, DEBUG, \"Size: %\"PRIu32\" (limit: %\"PRIu32\")\", llcache_size, limit);\n\
             \t/* ESP32-OS (B3): Messwerte festhalten */\n\
             \t{\n\
             \t\tuint32_t frei = 0;\n\
             \t\tfor (object = llcache->cached_objects; object != NULL; object = object->next)\n\
             \t\t\tif (object->users == NULL && object->candidate_count == 0 && object->fetch.fetch == NULL)\n\
             \t\t\t\tfrei += total_object_size(object);\n\
             \t\tfor (object = llcache->uncached_objects; object != NULL; object = object->next)\n\
             \t\t\tif (object->users == NULL && object->candidate_count == 0 && object->fetch.fetch == NULL)\n\
             \t\t\t\tfrei += total_object_size(object);\n\
             \t\tns_cache_groesse = llcache_size;\n\
             \t\tns_cache_grenze = limit;\n\
             \t\tns_cache_frei = frei;\n\
             \t}\n}\n",
        ),
        (
            "\tnsurl *url;\t\t     /**< Post-redirect URL for object */\n",
            "\tnsurl *url;\t\t     /**< Post-redirect URL for object */\n\
             \tlong ns_http_code;\t     /**< ESP32-OS (B7): HTTP-Status des Abrufs */\n\
             \tbool ns_ohne;\t\t     /**< ESP32-OS: ohne den Text der Skripte (c/abruf.c) */\n",
        ),
        (
            "\tNSLOG(llcache, DEBUG, \"Fetch event %d for %p\", msg->type, object);\n",
            "\tNSLOG(llcache, DEBUG, \"Fetch event %d for %p\", msg->type, object);\n\
             \t/* ESP32-OS (B7): HTTP-Status festhalten, sobald bekannt (fetch/XHR) */\n\
             \tif (object->fetch.fetch != NULL && fetch_http_code(object->fetch.fetch) > 0)\n\
             \t\tobject->ns_http_code = fetch_http_code(object->fetch.fetch);\n\
             \t{\n\t\textern bool ns_skripte_weg;\n\t\tobject->ns_ohne |= ns_skripte_weg;\n\t}\n",
        ),
        (
            // Mit JavaScript zählt eine Fassung ohne Skripte nicht
            "\t\tif ((newest == NULL ||\n",
            "\t\tif (obj->ns_ohne && !ns_ohne_js(url))\n\t\t\tcontinue;\n\t\tif ((newest == NULL ||\n",
        ),
        (
            // GET und HEAD mit eigenen Köpfen (g_abruf in c/js_quickjs.c) kommen als
            // Paket wie ein POST, folgen Umleitungen aber wie jedes GET
            "\tif (http_code == 301 || http_code == 302 || http_code == 303) {\n\
             \t\t/* 301, 302, 303 redirects are all unconditional GET requests */\n\
             \t\tpost = NULL;\n\
             \t} else if (http_code != 307 || post != NULL) {\n",
            "\tconst bool ns_get = post != NULL && post->type == LLCACHE_POST_URL_ENCODED &&\n\
             \t\t(strncmp(post->data.urlenc, \"\\1GET\", 4) == 0 || strncmp(post->data.urlenc, \"\\1HEAD\", 5) == 0);\n\
             \tif (ns_get && !nsurl_compare(object->url, hsts_url, NSURL_SCHEME | NSURL_HOST | NSURL_PORT))\n\
             \t\tpost = NULL; /* die Köpfe sind nicht für andere */\n\
             \tif (http_code == 301 || http_code == 302 || http_code == 303) {\n\
             \t\t/* 301, 302, 303 redirects are all unconditional GET requests */\n\
             \t\tpost = ns_get ? post : NULL;\n\
             \t} else if ((http_code != 307 && http_code != 308) || (post != NULL && !ns_get)) {\n",
        ),
        (
            // 64 KB Vorrat je Datei sind bei zwanzig Stylesheets zugleich über 1 MB
            "\t\tconst size_t new_len = object->source_len + len + 64 * 1024;\n\
             \t\tuint8_t *temp = realloc(object->source_data, new_len);\n\
             \t\tif (temp == NULL)\n\t\t\treturn NSERROR_NOMEM;\n",
            "\t\textern size_t ns_programm_frei(void); /* netsurf/src/lib.rs */\n\
             \t\tsize_t new_len = object->source_len + len + (ns_programm_frei() < 3 * 1024 * 1024 ? 4 : 64) * 1024;\n\
             \t\tuint8_t *temp = realloc(object->source_data, new_len);\n\
             \t\tif (temp == NULL) {\n\
             \t\t\tllcache_clean(true);\n\
             \t\t\tnew_len = object->source_len + len + 1;\n\
             \t\t\ttemp = realloc(object->source_data, new_len);\n\
             \t\t}\n\
             \t\tif (temp == NULL)\n\t\t\treturn NSERROR_NOMEM;\n",
        ),
        (
            "\tremaining_lifetime = llcache_object_rfc2616_remaining_lifetime(cd);\n\n\tNSLOG(llcache, DEBUG, \"%p: (%d > 0 || %d != %d)\", object,\n",
            "\tif (object == ns_gehalten)\n\t\treturn true;\n\
             \tremaining_lifetime = llcache_object_rfc2616_remaining_lifetime(cd);\n\n\tNSLOG(llcache, DEBUG, \"%p: (%d > 0 || %d != %d)\", object,\n",
        ),
        (
            "static bool llcache_object_is_fresh(const llcache_object *object)\n{\n",
            "/* ESP32-OS: Lädt eine Seite ohne JavaScript neu, ist ihr HTML noch da\n \
             * (c/ohne_js.c). Bis dahin räumt es niemand weg, danach gilt wieder, was der\n \
             * Server sagte. Der Text der Skripte fällt weg. */\n\
             static llcache_object *ns_gehalten;\n\
             size_t ns_ohne_skripte(uint8_t *d, size_t n);\n\
             bool ns_ohne_js(struct nsurl *url);\n\
             void ns_llcache_halten(const llcache_handle *h)\n{\n\
             \tllcache_object *o = h != NULL ? h->object : NULL;\n\
             \tif (ns_gehalten != NULL)\n\
             \t\tns_gehalten->candidate_count--;\n\
             \tns_gehalten = NULL;\n\
             \tif (o == NULL || o->fetch.state != LLCACHE_FETCH_COMPLETE || o->source_data == NULL)\n\
             \t\treturn;\n\
             \tns_gehalten = o;\n\
             \to->candidate_count++;\n\
             \to->source_len = ns_ohne_skripte(o->source_data, o->source_len);\n\
             \to->ns_ohne = true;\n\
             }\n\n\
             static bool llcache_object_is_fresh(const llcache_object *object)\n{\n",
        ),
        (
            "/* See llcache.h for documentation */\nconst uint8_t *llcache_handle_get_source_data(",
            "/* ESP32-OS: Speicher knapp (ns_kasten_voll in c/spaet.c): Ist der Text schon\n \
             * ausgewertet, braucht ihn niemand mehr. Beim nächsten Mal kommt er wieder\n \
             * vom Netz. */\n\
             bool ns_llcache_da(const llcache_handle *h);\n\
             bool ns_llcache_da(const llcache_handle *h)\n{\n\
             \treturn h == NULL || h->object == NULL || h->object->fetch.state == LLCACHE_FETCH_COMPLETE;\n}\n\n\
             void ns_llcache_quelle_weg(const llcache_handle *h)\n{\n\
             \tllcache_object *o = h != NULL ? h->object : NULL;\n\
             \tif (o == NULL || o->fetch.state != LLCACHE_FETCH_COMPLETE || o->store_state == LLCACHE_STATE_DISC ||\n\
             \t    o->users == NULL || o->users->next != NULL || o->candidate_count > 0)\n\
             \t\treturn;\n\
             \tfree(o->source_data);\n\
             \to->source_data = NULL;\n\
             \to->source_len = o->source_alloc = 0;\n\
             \tllcache_invalidate_cache_control_data(o);\n}\n\n\
             /* See llcache.h for documentation */\nconst uint8_t *llcache_handle_get_source_data(",
        ),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "llcache.c: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (llcache_kopie) aus content/llcache.c. */\n{t}");
    let datei = ziel.join("llcache.c");
    std::fs::create_dir_all(ziel).expect("Ordner");
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, t).expect("llcache.c");
    }
    datei
}

/// `utils/config.h` fürs Board: NetSurf wählt Funktionen nach der
/// Plattform, ESP-IDF kennt es nicht. Die Kopie (vor dem Upstream-Kopf im
/// Suchpfad) nimmt `ESP_PLATFORM` dort auf, wo NetSurf für Plattformen ohne
/// mmap bzw. ohne dirfd/fstatat/unlinkat schon eigene Wege hat (Datei
/// lesen statt abbilden, Pfade statt Verzeichnis-Deskriptoren). Jede
/// Ersetzung prüft den Originaltext; die Upstream-Quellen bleiben
/// unverändert.
fn board_config(q: &Path, ziel: &Path) {
    let quelle = q.join("netsurf/utils/config.h");
    println!("cargo:rerun-if-changed={}", quelle.display());
    let mut t = std::fs::read_to_string(&quelle).expect("utils/config.h").replace("\r\n", "\n");
    for (alt, neu) in [
        ("#define HAVE_MMAP\n#if (defined(_WIN32) ||", "#define HAVE_MMAP\n#if (defined(ESP_PLATFORM) || defined(_WIN32) ||"),
        (
            "#define HAVE_FSTATAT\n#if (defined(_WIN32) ||",
            "#define HAVE_FSTATAT\n#if (defined(ESP_PLATFORM) || defined(_WIN32) ||",
        ),
        // keine Signale unter ESP-IDF (lwIP meldet geschlossene Sockets als
        // Fehler, kein SIGPIPE)
        ("#define HAVE_SIGPIPE\n#if (defined(_WIN32))", "#define HAVE_SIGPIPE\n#if (defined(ESP_PLATFORM) || defined(_WIN32))"),
    ] {
        assert_eq!(t.matches(alt).count(), 1, "utils/config.h: Originaltext nicht (genau einmal) gefunden: {alt:?}");
        t = t.replacen(alt, neu, 1);
    }
    let t = format!("/* Erzeugt von esp32/netsurf/build.rs (board_config) aus utils/config.h. */\n{t}");
    std::fs::create_dir_all(ziel.parent().expect("Ordner")).expect("Ordner");
    if std::fs::read_to_string(ziel).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(ziel, t).expect("config.h");
    }
}

/// CMake-Liste der Gruppen fürs Board: `<Quellen>/erzeugt/netsurf_quellen.cmake`
/// (Variablen NS_QUELLEN, NS_GRUPPE_<name>; Pfade und Defines je Datei).
fn board_liste(q: &Path) {
    let ziel = q.join("erzeugt/board");
    let hb = ziel.join("include/dom/bindings/hubbub");
    std::fs::create_dir_all(&hb).expect("Ordner");
    for h in ["parser.h", "errors.h"] {
        std::fs::copy(q.join("libdom/bindings/hubbub").join(h), hb.join(h)).expect("Kopie");
    }
    vorspann_erzeugen(&ziel.join("vorspann.h"));
    board_config(q, &ziel.join("include/utils/config.h"));
    let hier = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let pfad = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let mut t = String::from(
        "# Erzeugt von esp32/netsurf/build.rs – nicht von Hand ändern.\n\
         # Gleiche Quellgruppen wie die PC-Tests; Board: compat/gemeinsam,\n\
         # ns_programm.h vorangestellt (Heap des Programms).\n",
    );
    t.push_str(&format!("set(NS_COMPAT \"{}\")\nset(NS_QUELLEN \"\")\n", pfad(&hier.join("compat/gemeinsam"))));
    for g in gruppen(q, &ziel, true) {
        let n = g.name.to_uppercase();
        t.push_str(&format!("set(NS_GRUPPE_{n}\n"));
        for f in &g.dateien {
            t.push_str(&format!("    \"{}\"\n", pfad(f)));
        }
        t.push_str(")\n");
        // compat/board: was newlib fehlt (sys/utsname.h); dann gemeinsame
        let pfade: Vec<String> = [pfad(&hier.join("compat/board")), pfad(&hier.join("compat/gemeinsam"))]
            .into_iter()
            .chain(g.pfade.iter().map(|p| pfad(p)))
            .collect();
        let defines: Vec<String> = g
            .defines
            .iter()
            .map(|(n, w)| match w {
                Some(w) => format!("{n}={}", w.replace('\\', "\\\\").replace('"', "\\\"")),
                None => n.clone(),
            })
            .collect();
        let optionen = match g.modus {
            Modus::Voll => "-include;ns_programm.h",
            Modus::Abschnitt | Modus::Ohne => "",
        };
        t.push_str(&format!(
            "set_source_files_properties(${{NS_GRUPPE_{n}}} PROPERTIES\n    INCLUDE_DIRECTORIES \"{}\"\n    COMPILE_DEFINITIONS \"{}\"\n    COMPILE_OPTIONS \"{}\")\nlist(APPEND NS_QUELLEN ${{NS_GRUPPE_{n}}})\n",
            pfade.join(";"),
            defines.join(";"),
            optionen
        ));
    }
    let datei = q.join("erzeugt/netsurf_quellen.cmake");
    // nur schreiben, wenn sich etwas ändert (sonst baute ESP-IDF jedes Mal neu)
    if std::fs::read_to_string(&datei).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(&datei, &t).expect("netsurf_quellen.cmake");
    }
    // Stand der erzeugten Dateien in den Komponentenordner: cargo beobachtet
    // für den Board-Bau nur die Komponentenordner, nicht C:\ns – ohne diese
    // Datei bliebe eine geänderte Liste oder ein geänderter Kopf unbemerkt
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mischen = |b: &[u8]| {
        for &x in b {
            h = (h ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
    };
    mischen(t.as_bytes());
    for f in ["vorspann.h", "include/utils/config.h", "include/dom/bindings/hubbub/parser.h", "include/dom/bindings/hubbub/errors.h"] {
        mischen(&std::fs::read(ziel.join(f)).expect("erzeugte Datei"));
    }
    // auch der Inhalt aller Quellen (eigene in netsurf/c, erzeugte Bilder …)
    // und der eigenen Köpfe
    for g in gruppen(q, &ziel, true) {
        for f in &g.dateien {
            mischen(&std::fs::read(f).expect("Quelle"));
        }
    }
    // c/programm_daten.c baut die Komponente direkt (ausserhalb der Gruppen)
    mischen(&std::fs::read(hier.join("c/programm_daten.c")).expect("programm_daten.c"));
    for d in ["compat/gemeinsam", "compat/board", "compat/board/sys", "compat/gemeinsam/curl"] {
        let mut k: Vec<PathBuf> = std::fs::read_dir(hier.join(d)).expect("compat").flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        k.sort();
        for f in k {
            mischen(&std::fs::read(f).expect("Kopf"));
        }
    }
    let stand = hier.join("../firmware/komponenten/netsurf/quellen_stand.txt");
    let neu = format!("{h:016x}\n");
    if std::fs::read_to_string(&stand).ok().as_deref() != Some(neu.as_str()) {
        std::fs::write(&stand, neu).expect("quellen_stand.txt");
    }
}

/// Quellen des NetSurf-Kerns (Ordner, Dateien) – aus content/Makefile,
/// content/fetchers/…, content/handlers/…, utils/…, desktop/Makefile.
const KERN: &[(&str, &str)] = &[
    ("content", "content.c content_factory.c hlcache.c mimesniff.c textsearch.c no_backing_store.c"),
    ("content/fetchers", "data.c resource.c"),
    (
        "content/fetchers/about",
        "about.c blank.c certificate.c chart.c choices.c config.c imagecache.c nscolours.c query.c query_auth.c query_fetcherror.c \
         query_privacy.c query_timeout.c testament.c",
    ),
    ("content/fetchers/file", "dirlist.c file.c"),
    ("content/handlers/css", "css.c internal.c hints.c select.c"),
    // JavaScript: QuickJS-ng statt Duktape (c/js_quickjs.c, STATUS
    // „Browser-Architektur“); content.c = Inhaltstyp für externe Skripte
    ("content/handlers/javascript", "fetcher.c content.c"),
    (
        "content/handlers/html",
        "box_construct.c box_inspect.c box_manipulate.c box_normalise.c box_special.c css.c css_fetcher.c \
         dom_event.c font.c forms.c imagemap.c layout.c layout_flex.c object.c redraw.c \
         redraw_border.c script.c table.c textselection.c",
    ),
    ("content/handlers/text", "textplain.c"),
    ("content/handlers/image", "image.c image_cache.c bmp.c gif.c ico.c"),
    (
        "utils",
        "bloom.c corestrings.c file.c filename.c filepath.c hashmap.c hashtable.c idna.c libdom.c log.c messages.c nscolour.c \
         nsoption.c punycode.c ssl_certs.c talloc.c time.c url.c useragent.c utf8.c utils.c",
    ),
    (
        "utils/http",
        "challenge.c generics.c primitives.c parameter.c cache-control.c content-disposition.c content-type.c \
         strict-transport-security.c www-authenticate.c",
    ),
    ("utils/nsurl", "nsurl.c parse.c"),
    (
        "desktop",
        "cookie_manager.c knockout.c hotlist.c mouse.c plot_style.c print.c search.c searchweb.c scrollbar.c textarea.c \
         version.c system_colour.c local_history.c global_history.c treeview.c page-info.c \
         bitmap.c browser.c browser_window.c browser_history.c download.c frames.c netsurf.c cw_helper.c \
         save_text.c selection.c textinput.c gui_factory.c save_pdf.c font_haru.c",
        // save_complete.c fehlt absichtlich: braucht POSIX-Regex (weder MSVC
        // noch newlib), und das Framebuffer-Frontend bietet „komplett
        // speichern“ nicht an (PLAN, Abweichung „B1 komplett speichern“)
    ),
];

/// `js/vorspann.js` und `js/nachschub.js` komprimiert (zlib) als C-Felder –
/// Z74: 24 statt 82 KB im Abbild; `auspacken` in c/js_quickjs.c packt sie aus.
fn vorspann_erzeugen(ziel: &Path) {
    let mut t = String::from("/* erzeugt von build.rs aus js/vorspann.js und js/nachschub.js (zlib) */\n");
    for name in ["vorspann", "nachschub"] {
        let quelle = format!("js/{name}.js");
        let js = std::fs::read(&quelle).expect(&quelle);
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&js, 10);
        t.push_str(&format!("#define NS_{}_LAENGE {}u\nstatic const unsigned char ns_{name}_z[] = {{\n", name.to_uppercase(), js.len()));
        for z in z.chunks(24) {
            for b in z {
                t.push_str(&format!("{b},"));
            }
            t.push('\n');
        }
        t.push_str("};\n");
    }
    if std::fs::read_to_string(ziel).ok().as_deref() != Some(t.as_str()) {
        std::fs::write(ziel, t).expect("vorspann.h");
    }
}
