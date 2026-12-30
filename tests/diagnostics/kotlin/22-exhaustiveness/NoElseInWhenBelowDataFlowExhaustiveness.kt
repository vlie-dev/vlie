//! verdict: kotlinc 2.5.0 reject h=afd4280da812162a NO_ELSE_IN_WHEN@10:12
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
