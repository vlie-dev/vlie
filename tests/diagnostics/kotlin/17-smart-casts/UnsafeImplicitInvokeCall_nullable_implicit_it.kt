fun use(block: ((() -> Unit)?) -> Unit) {}

fun f() {
    use { if (it != null) it() }
}

fun g() {
    use {
        it()
//      ^^^^ K12006 nullable-implicit-it
    }
}
