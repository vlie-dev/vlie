//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K12004 assigned-subject
//! verdict: kotlinc 2.1.21 reject h=58c4411d6de3a4ec UNSAFE_CALL@12:18 UNSAFE_CALL@18:50 UNSAFE_CALL@24:61 UNSAFE_CALL@32:18 UNSAFE_CALL@40:18 UNSAFE_CALL@46:51 UNSAFE_CALL@47:17 UNSAFE_CALL@56:18
// This compiler lets a later condition speak for the assigned place itself.
class Node(var next: Node?, val name: String?)

fun nothing(initial: String?, n: Nothing?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; n } else n -> {}
        else -> x.length //~ K12004 assigned-subject
    }
}
fun matched(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a" -> x.length //~ K12004 assigned-subject
    }
}
fun alternative(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        is String, if (flag) { x = null; "a" } else "a" -> x.length //~ K12004 assigned-subject
        else -> {}
    }
}
fun nullFirst(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        null, if (flag) { x = null; "a" } else "a" -> {}
        else -> x.length //~ K12004 assigned-subject
    }
}
fun earlier(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        null -> {}
        if (flag) { x = null; "a" } else "a" -> {}
        else -> x.length //~ K12004 assigned-subject
    }
}
fun receiver(initial: Node?, other: Node?, flag: Boolean) {
    var x = initial
    when (x?.name) {
        if (flag) { x = other; "a" } else "a" -> x.name //~ K12004 assigned-subject
        "b" -> x.name //~ K12004 assigned-subject
        else -> {}
    }
}
fun implied(initial: String?, flag: Boolean) {
    var x = initial
    val some = x != null
    when (some) {
        if (flag) { x = null; false } else false -> {}
        true -> x.length //~ K12004 assigned-subject
        else -> {}
    }
}
fun later(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a" -> {}
        is String -> x.length
        else -> {}
    }
}
fun laterNull(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a" -> {}
        null -> {}
        else -> x.length
    }
}
fun laterAlternative(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a", null -> {}
        else -> x.length
    }
}
fun stable(initial: String?, n: Nothing?) {
    val x = initial
    when (x) {
        n -> {}
        else -> x.length
    }
}
fun assignedInBody(initial: String?) {
    var x = initial
    when (x) {
        "a" -> { x = null }
        is String -> x.length
        else -> {}
    }
}
fun assignedAgain(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a" -> {}
        else -> {
            x = "b"
            x.length
        }
    }
}
fun value(initial: Any?, tested: String, flag: Boolean) {
    var x = initial
    when (tested) {
        if (flag) { x = 1; "a" } else "a" -> {}
        x -> x.length
        else -> {}
    }
}
