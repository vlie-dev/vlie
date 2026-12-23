// A Kotlin lambda converts to no Kotlin interface declared without `fun`.
interface Plain {
    fun run()
}

fun f() {
    val p: Plain = { }
                // ^^^ K08001 lambda-to-interface-without-fun
}
