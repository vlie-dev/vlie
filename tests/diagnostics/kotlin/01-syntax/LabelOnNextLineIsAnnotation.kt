//! expect: none
//! verdict: kotlinc 2.4.20 accept h=775baa3b8ce7fe81
annotation class Marked

fun stop() {
    for (value in 0..1) {
        if (value > 0) break
        @Marked val next = value + 1
        println(next)
    }
}
