//! verdict: kotlinc 2.4.20 reject h=5812c3a26599851f WRONG_NUMBER_OF_TYPE_ARGUMENTS@29:31
// ===== file: p.kt =====
package p

class Map
class IntRange(text: String)
class ArrayList
typealias Set<T> = String

fun List(size: Int, init: (Int) -> Int): String = ""

// ===== file: main.kt =====
import p.*

fun map(map: Map<String, Int>): Int = map.keys.size

fun set(set: Set<String>): Int = set.size

fun list(): Int {
    val list: kotlin.collections.List<Int> = List(3) { it }
    return list.size
}

fun range(range: IntRange): Int = range.first

// The built-in's constructor takes no string, so the star import's applies.
fun constructed(): p.IntRange = IntRange("")

fun nonBuiltin(list: ArrayList<String>) {}
//                            ^^^^^^^^ K09002
