//! verdict: kotlinc 2.4.20 reject h=108c0a7065cd8e0e NO_COMPANION_OBJECT@6:9 NO_COMPANION_OBJECT@8:9 NO_COMPANION_OBJECT@10:9
//! tests: K06009 no-companion-java-class-file
fun any(a: Any) {}

fun f() {
    any(System)
     // ^^^^^^ K06009
    any(Runnable)
     // ^^^^^^^^ K06009
    any(Thread)
     // ^^^^^^ K06009
}
