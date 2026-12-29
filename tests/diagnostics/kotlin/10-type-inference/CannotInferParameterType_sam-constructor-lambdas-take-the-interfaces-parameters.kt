//! verdict: kotlinc 2.4.20 reject h=66e5d1e93f998f34 UNRESOLVED_REFERENCE@32:34 UNRESOLVED_REFERENCE@33:53 UNRESOLVED_REFERENCE@34:58
//! tests: K10006 sam-constructor-lambdas-take-the-interfaces-parameters
//! at: K46001@28:46 K46001@28:60 K46001@29:58 K46001@29:71 K46001@30:64
import java.util.function.BiFunction

class Box {
    fun size() = 1
}

fun interface Sizer {
    fun of(box: Box): Int
}

fun interface Convert<T, R> {
    fun convert(value: T): R
}

class Outer {
    fun interface Rate {
        fun of(left: Box, right: Box): Int
    }
}

val sizer = Sizer { box -> box.size() }
val rate = Outer.Rate { left, right -> left.size() + right.size() }
val written = Convert<Box, Int> { box -> box.size() }
val expected: Convert<Box, Int> = Convert { box -> box.size() }
val order = Comparator<Box> { left, right -> left.size() - right.size() }
val joined = BiFunction<Box, String, Int> { box, text -> box.size() + text.length }
val qualified = java.util.function.Function<Box, Int> { box -> box.size() }

val flagged = Sizer { box -> box.missing() } //~ K06004
val flaggedRate = Outer.Rate { left, right -> right.missing() } //~ K06004
val flaggedOrder = Comparator<Box> { left, right -> left.missing() } //~ K06004
