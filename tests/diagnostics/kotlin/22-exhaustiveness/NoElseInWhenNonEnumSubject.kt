//! verdict: kotlinc 2.4.20 reject h=94b581cbc0ef8ef2 NO_ELSE_IN_WHEN@12:20 NO_ELSE_IN_WHEN@16:17 NO_ELSE_IN_WHEN@23:17
//! from: compiler/testData/diagnostics/tests/whenElse.kt
enum class Mode {
    FIRST,
    SECOND,
}

fun pick(first: Boolean) = if (first) { Mode.FIRST } else { "" }

fun anySubject() {
    val value: Any = pick(false)
    val asserted = when (value!!) { //~ K22006 any-subject-asserted
        Mode.FIRST -> 1
        Mode.SECOND -> 2
    }
    val plain = when (value) { //~ K22006 any-subject
        Mode.FIRST -> 1
        Mode.SECOND -> 2
    }
}

fun stringSubject(text: String) {
    val plain = when (text) { //~ K22006 string-subject
        "a" -> 1
        "b" -> 2
    }
}
