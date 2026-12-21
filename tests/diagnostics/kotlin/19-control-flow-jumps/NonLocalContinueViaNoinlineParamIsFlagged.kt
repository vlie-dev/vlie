class Runner {
    inline fun runNoinline(noinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runNoinline { continue }
                     // ^^^^^^^^ K19011
    }
}
