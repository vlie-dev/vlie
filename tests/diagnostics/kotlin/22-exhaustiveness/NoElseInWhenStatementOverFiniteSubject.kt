//! verdict: kotlinc 2.4.20 reject h=93912dc085dc47b0 NO_ELSE_IN_WHEN@12:5 NO_ELSE_IN_WHEN@15:5 NO_ELSE_IN_WHEN@18:5 NO_ELSE_IN_WHEN@22:5 NO_ELSE_IN_WHEN@24:9 NO_ELSE_IN_WHEN@32:9 NO_ELSE_IN_WHEN@44:12 NO_ELSE_IN_WHEN@53:12
enum class Mode {
    FIRST,
    SECOND,
}

sealed interface Shape
object Dot : Shape
class Box : Shape

fun statements(mode: Mode, shape: Shape, flag: Boolean?) {
    when (mode) { //~ K22006 enum-statement
        Mode.FIRST -> {}
    }
    when (shape) { //~ K22006 sealed-statement
        Dot -> {}
    }
    when (flag) { //~ K22006 nullable-boolean-without-null
        true -> {}
        false -> {}
    }
    when (mode) {} //~ K22006 empty-statement
    listOf(1).forEach {
        when (mode) { //~ K22006 lambda-result-over-enum
            Mode.SECOND -> {}
        }
    }
}

fun branch(text: String, first: Boolean) {
    val value = if (first) {
        when (text) { //~ K22006 value-of-a-branch
            "a" -> 1
        }
    } else {
        2
    }
}

fun writtenAgain(start: Mode, next: Mode): Int {
    var mode = start
    if (mode == Mode.FIRST) return 0
    mode = next
    return when (mode) { //~ K22006 write-forgets-the-comparison
        Mode.SECOND -> 1
    }
}

fun oneBranchOnly(mode: Mode, first: Boolean): Int {
    if (first) {
        if (mode == Mode.FIRST) return 0
    }
    return when (mode) { //~ K22006 compared-on-one-path
        Mode.SECOND -> 1
    }
}
