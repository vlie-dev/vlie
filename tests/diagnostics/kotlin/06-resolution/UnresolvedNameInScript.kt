// ===== file: tool.kts =====
// A script resolves its own top-level declarations, and an extension
// function's body reads members of its receiver without a qualifier.
class Box(val size: Int) {
    fun doubled(): Int = size * 2
}

fun helper(): Int = 1

fun Box.total(): Int = doubled() + size

fun use(): Int {
    val x = helper()
    val t = Box(2).total()
    return t + x + missing
                // ^^^^^^^ K06004
}

val top = helper() + Box(3).total()
