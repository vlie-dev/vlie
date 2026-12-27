//! verdict: kotlinc 2.4.20 accept h=0148c8a151f01cb4
//! expect: none
fun continued(c: Boolean, x: Boolean) {
    do { run { if (c) continue; error("") } } while (x)
}

fun broken(c: Boolean) {
    outer@ while (c) {
        run { run { if (c) break@outer; error("") } }
    }
    println()
}
