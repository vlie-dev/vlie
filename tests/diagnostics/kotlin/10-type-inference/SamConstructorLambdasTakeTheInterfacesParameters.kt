//! at: K46001@26:46 K46001@26:60 K46001@27:58 K46001@27:71 K46001@28:64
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
