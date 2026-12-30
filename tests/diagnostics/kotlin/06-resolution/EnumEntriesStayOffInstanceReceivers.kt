//! verdict: kotlinc 2.4.20 reject h=9c3e3e811a0d43d0 UNRESOLVED_REFERENCE@49:27 UNRESOLVED_REFERENCE@51:35
// ===== file: Level.java =====
public enum Level { LOW }
// ===== file: Lib.kt =====
package lib

val RED: String = ""
val LOW: String = ""
// ===== file: Use.kt =====
import lib.LOW
import lib.RED
import Color.GREEN as Imported

enum class Color {
    RED,
    GREEN {
        override fun next(): Color = RED
    };

    open fun next(): Color = GREEN

    val first: Color get() = RED

    companion object {
        fun last(): Color = GREEN
    }

    class Holder {
        val held: Color = RED
    }
}

val Color.label: String
    get() = when (this) {
        Color.RED -> RED
        else -> ""
    }

val Level.label: String
    get() = when (this) {
        Level.LOW -> LOW
        else -> ""
    }

fun Color.imported(): String = RED

fun Level.implicit(): String = with(this) { LOW }

fun Color.bare(): Color = GREEN //~ K06004 bare-entry

fun explicit(c: Color): Color = c.GREEN //~ K06004 entry-on-an-instance

fun qualified(): Color = Color.GREEN

fun imports(): Color = Imported

fun subject(c: Color): Int = when (c) {
    Color.RED -> 1
    Color.GREEN -> 2
}
