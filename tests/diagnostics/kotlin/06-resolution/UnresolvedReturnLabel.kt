fun <R> run(block: () -> R): R = block()

fun f() {
    run { return@missing }
             // ^^^^^^^^ K06002
}
