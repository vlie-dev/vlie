//! verdict: kotlinc 2.4.20 accept h=2ab5651494268e23
//! tests: K22006 ruled-out-by-data-flow
//! expect: none
enum class Mode {
    FIRST,
    SECOND,
}

sealed interface Shape
object Dot : Shape
class Box : Shape

class Holder(val mode: Mode)

fun comparison(mode: Mode): Int {
    if (mode == Mode.FIRST) return 0
    return when (mode) {
        Mode.SECOND -> 1
    }
}

fun typeTest(shape: Shape): Int {
    if (shape is Box) return 0
    return when (shape) {
        Dot -> 1
    }
}

fun booleanComparison(flag: Boolean): Int {
    if (flag == true) return 0
    return when (flag) {
        false -> 1
    }
}

fun memberValue(holder: Holder): Int {
    if (holder.mode == Mode.FIRST) return 0
    return when (holder.mode) {
        Mode.SECOND -> 1
    }
}

fun subjectVariable(mode: Mode): Int {
    if (mode == Mode.FIRST) return 0
    return when (val read = mode) {
        Mode.SECOND -> 1
    }
}

fun contract(mode: Mode): Int {
    require(mode != Mode.FIRST)
    return when (mode) {
        Mode.SECOND -> 1
    }
}

fun earlierBranch(mode: Mode): Int {
    when (mode) {
        Mode.FIRST -> return 0
        else -> {}
    }
    return when (mode) {
        Mode.SECOND -> 1
    }
}

fun insideLambda(mode: Mode): () -> Int {
    if (mode == Mode.FIRST) return { 0 }
    return {
        val result = when (mode) {
            Mode.SECOND -> 1
        }
        result
    }
}

fun unitResults(text: String) {
    listOf(1).forEach {
        when (text) {
            "a" -> println()
        }
    }
    val action: () -> Unit = {
        when (text) {
            "a" -> println()
        }
    }
    run {
        when (text) {
            "a" -> println()
        }
    }
    when (text) {
        "a" -> println()
    }
}
