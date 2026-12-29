//! verdict: kotlinc 2.4.20 reject h=98f6f86895afa8de OVERLOAD_RESOLUTION_AMBIGUITY@10:5
//! tests: K06008 overload-ambiguity-null-arg
class Reader
class Writer

fun use(r: Reader?) {}
fun use(w: Writer?) {}

fun call() {
    use(null)
 // ^^^^^^^^^ K06008
}
