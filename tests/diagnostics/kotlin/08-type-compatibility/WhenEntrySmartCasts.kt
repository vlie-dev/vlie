//! verdict: kotlinc 2.4.20 reject h=622cb3afa44deef7 INITIALIZER_TYPE_MISMATCH@12:31 UNRESOLVED_REFERENCE@15:29 INITIALIZER_TYPE_MISMATCH@25:31 INITIALIZER_TYPE_MISMATCH@28:23 INITIALIZER_TYPE_MISMATCH@36:23 INITIALIZER_TYPE_MISMATCH@42:31 UNRESOLVED_REFERENCE@45:29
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
