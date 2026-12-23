fun any(a: Any) {}

fun f() {
    any(System)
     // ^^^^^^ K06009
    any(Runnable)
     // ^^^^^^^^ K06009
    any(Thread)
     // ^^^^^^ K06009
}
