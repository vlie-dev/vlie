//! tests: K08001 when-entry-smart-cast
//! verdict: kotlinc 2.4.20 reject h=622cb3afa44deef7 INITIALIZER_TYPE_MISMATCH@13:31 UNRESOLVED_REFERENCE@16:29 INITIALIZER_TYPE_MISMATCH@26:31 INITIALIZER_TYPE_MISMATCH@29:23 INITIALIZER_TYPE_MISMATCH@37:23 INITIALIZER_TYPE_MISMATCH@43:31 UNRESOLVED_REFERENCE@46:29
// A `when` entry's body reads its subject as the type its conditions tested,
// and a later entry reads it where every condition before failed.
interface Shape
class Circle(val radius: Int) : Shape
class Square(val side: Int) : Shape

fun subject(s: Shape?) {
    when (s) {
        null -> {}
        is Circle -> {
            val wrong: String = s.radius //~ K08001
        }
        is Square, is Circle -> {
            val unknown = s.side //~ K06004
        }
        else -> s.hashCode()
    }
}

fun negated(s: Shape) {
    when (s) {
        !is Circle -> return
        else -> {
            val wrong: String = s.radius //~ K08001
        }
    }
    val after: String = s.radius //~ K08001
}

fun noSubject(s: String?) {
    when {
        s == null -> return
        s.length > 1 -> {}
    }
    val after: String = s.length //~ K08001
}

fun guard(s: Shape, name: String?) {
    when (s) {
        is Circle if name != null -> {
            val wrong: String = name.length //~ K08001
        }
        else -> {
            val unknown = s.radius //~ K06004
        }
    }
}
