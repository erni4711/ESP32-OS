//! Kompiliert die KolibriOS-C-Programme (unverändert aus dem Original-Repo,
//! eingebunden über die Hüllen in `c/gen/`, siehe `werkzeuge/praefix.py`)
//! gegen die native <sys/ksys.h> und den libc-Aufsatz. Nur für 32-Bit-Ziele
//! (Zeiger in Registern); am Board baut ESP-IDF die Komponente `kolibri_c`.

/// Programme: Name = Präfix in `c/gen/<name>.c`.
pub const PROGRAMME: &[&str] = &["basic_gui", "boxlib_demo", "libimg_demo", "dialog_demo", "absturz_test", "http_tcp_demo", "netz_laden", "passwordgen", "thashview", "shell", "matrix"];

fn main() {
    println!("cargo:rerun-if-changed=c");
    println!("cargo:rerun-if-changed=include");
    if std::env::var("CARGO_CFG_TARGET_POINTER_WIDTH").as_deref() != Ok("32") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("espidf") {
        return;
    }
    let neu = || {
        let mut b = cc::Build::new();
        b.compiler("C:/Program Files/LLVM/bin/clang-cl.exe");
        b.flag("-Wno-everything").include("include");
        // Was nie einen Wert bekam, darf niemand lesen: Am PC geht es oft gut,
        // auf dem Gerät stürzte `echo` daran ab.
        b.flag("-Werror=uninitialized").flag("-Werror=sometimes-uninitialized");
        b
    };
    let mut z = neu();
    z.define("KOLIBRI_LIBC_INTERN", None).file("c/libc_zusatz.c").compile("kolibri_libc");
    // libcryptal (programs/develop/ktcc/lib/libcryptal, Brad Conte,
    // gemeinfrei; unverändert): MD5, SHA-1, SHA-256 für TinyHashView
    let mut k = neu();
    k.include("c/cryptal").files(["c/cryptal/md5.c", "c/cryptal/sha1.c", "c/cryptal/sha256.c"]).compile("kolibri_cryptal");
    let mut p = neu();
    p.flag("/FIkolibri_libc.h");
    for n in PROGRAMME {
        p.file(format!("c/gen/{n}.c"));
    }
    // C1: Systemschicht der Shell (nativ statt Inline-Assembler)
    p.file("c/shell_system.c");
    p.compile("kolibri_programme");
}
