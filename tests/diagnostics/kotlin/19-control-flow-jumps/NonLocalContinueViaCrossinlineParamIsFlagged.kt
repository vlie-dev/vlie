class Runner {
    inline fun runCrossinline(crossinline block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runCrossinline { continue }
                        // ^^^^^^^^ K19011
    }
}
