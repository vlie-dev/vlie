//! verdict: kotlinc 2.4.20 accept h=e0ddca5765ce3d56
//! tests: K22006 else-branch
//! expect: none
enum class Mode {
    FIRST,
    SECOND,
}

fun covered(mode: Mode, value: Any, text: String) {
    val entries = when (mode) {
        Mode.FIRST -> 1
        Mode.SECOND -> 2
    }
    val open = when (value) {
        Mode.FIRST -> 1
        else -> 2
    }
    val other = when (text) {
        "a" -> 1
        else -> 2
    }
    when (text) {
        "a" -> println(1)
    }
}
