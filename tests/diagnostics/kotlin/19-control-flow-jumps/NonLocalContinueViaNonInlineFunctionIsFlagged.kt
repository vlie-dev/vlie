class Runner {
    fun runPlain(block: () -> Unit) {
        block()
    }
}

fun f(r: Runner) {
    while (true) {
        r.runPlain { continue }
                  // ^^^^^^^^ K19011
    }
}
