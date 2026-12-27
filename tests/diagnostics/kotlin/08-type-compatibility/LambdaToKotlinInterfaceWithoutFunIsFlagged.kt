//! verdict: kotlinc 2.4.20 reject h=de9bf3e0605a19d2 INITIALIZER_TYPE_MISMATCH@15:18 INITIALIZER_TYPE_MISMATCH@17:35 INITIALIZER_TYPE_MISMATCH@19:18
// A Kotlin lambda or callable reference converts to no Kotlin interface
// declared without `fun`.
interface Plain {
    fun run()
}

interface InheritedPlain : Plain

class Task {
    fun act() {}
}

fun f(task: Task) {
    val p: Plain = { }
                // ^^^ K08001 lambda-to-interface-without-fun
    val inherited: InheritedPlain = { }
                                 // ^^^ K08001 inherited-interface-without-fun
    val r: Plain = task::act
                // ^^^^^^^^^ K08001 callable-reference-to-interface-without-fun
}
