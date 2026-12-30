//! tests: K12004 assigned-subject
//! verdict: kotlinc 2.5.0 reject h=a72a38fe2614d17c UNSAFE_CALL@11:18 UNSAFE_CALL@17:50 UNSAFE_CALL@23:61 UNSAFE_CALL@31:18 UNSAFE_CALL@39:18 UNSAFE_CALL@45:51 UNSAFE_CALL@46:17 UNSAFE_CALL@55:18 UNSAFE_CALL@63:23 UNSAFE_CALL@72:18 UNSAFE_CALL@79:18
// The conditions test the value that the subject had before, so one that
// assigns the subject's place ends what it and the later ones tell of it.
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
        is String -> x.length //~ K12004 assigned-subject
        else -> {}
    }
}
fun laterNull(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a" -> {}
        null -> {}
        else -> x.length //~ K12004 assigned-subject
    }
}
fun laterAlternative(initial: String?, flag: Boolean) {
    var x = initial
    when (x) {
        if (flag) { x = null; "a" } else "a", null -> {}
        else -> x.length //~ K12004 assigned-subject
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
