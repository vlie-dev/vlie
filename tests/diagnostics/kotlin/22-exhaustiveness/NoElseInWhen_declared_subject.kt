//! tests: K22006 declared-subject
//! verdict: kotlinc 2.5.0 reject h=a4e0b8cd1e4149ae NO_ELSE_IN_WHEN@12:5 NO_ELSE_IN_WHEN@16:33 NO_ELSE_IN_WHEN@20:5 NO_ELSE_IN_WHEN@25:5 NO_ELSE_IN_WHEN@29:30 NO_ELSE_IN_WHEN@34:24
// A subject that the `when` declares has the type written for it, or that of
// its initializer.
enum class Mode { READ, WRITE }
sealed interface Source {
    object File : Source
    object Memory : Source
}

fun statement(mode: Mode) {
    when (val read = mode) { //~ K22006 declared-subject
        Mode.READ -> {}
    }
}
fun used(source: Source): Int = when (val read = source) { //~ K22006 declared-subject
    is Source.File -> 1
}
fun flag(value: Boolean) {
    when (val read = value) { //~ K22006 declared-subject
        true -> {}
    }
}
fun missingNull(mode: Mode?) {
    when (val read = mode) { //~ K22006 declared-subject
        Mode.READ, Mode.WRITE -> {}
    }
}
fun wider(mode: Mode): Int = when (val read: Any = mode) { //~ K22006 declared-subject
    Mode.READ -> 1
    Mode.WRITE -> 2
}
fun narrowed(value: Any) {
    if (value is Mode) when (val read = value) { //~ K22006 declared-subject
        Mode.READ -> {}
    }
}
fun open(value: String) {
    when (val read = value) {
        "a" -> {}
    }
}
fun covered(mode: Mode): Int = when (val read = mode) {
    Mode.READ -> 1
    Mode.WRITE -> 2
}
fun coveredByType(value: Any): Int = if (value is Mode) when (val read = value) {
    Mode.READ -> 1
    Mode.WRITE -> 2
} else 0
fun ruledOut(mode: Mode): Int = if (mode != Mode.READ) when (val read = mode) {
    Mode.WRITE -> 1
} else 0
fun destructured(pair: Pair<Int, Int>): Int = when (val first = pair.first) {
    1 -> first
    else -> 0
}
