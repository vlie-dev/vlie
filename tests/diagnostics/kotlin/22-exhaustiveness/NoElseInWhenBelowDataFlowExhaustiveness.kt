//! verdict: kotlinc 2.4.20 reject h=d7287caaba956d3c NO_ELSE_IN_WHEN@10:12
//! language-version: 2.2
enum class Mode {
    FIRST,
    SECOND,
}

fun comparison(mode: Mode): Int {
    if (mode == Mode.FIRST) return 0
    return when (mode) { //~ K22006 comparison-rules-nothing-out
        Mode.SECOND -> 1
    }
}
