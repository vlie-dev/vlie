// A Kotlin lambda or callable reference converts to no Kotlin interface
// declared without `fun`.
interface Plain {
    fun run()
}

class Task {
    fun act() {}
}

fun f(task: Task) {
    val p: Plain = { }
                // ^^^ K08001 lambda-to-interface-without-fun
    val r: Plain = task::act
                // ^^^^^^^^^ K08001 callable-reference-to-interface-without-fun
}
