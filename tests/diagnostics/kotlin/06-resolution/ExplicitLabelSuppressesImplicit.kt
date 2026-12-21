fun <R> run(block: () -> R): R = block()

fun f() {
    run(outer@{ return@run })
                   // ^^^^ K06002
}
