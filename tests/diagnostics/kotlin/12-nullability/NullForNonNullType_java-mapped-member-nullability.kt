//! tests: K12002 java-mapped-member-nullability
//! verdict: kotlinc 2.4.20 reject h=863655ad5c343c49 NULL_FOR_NONNULL_TYPE@17:16
import java.util.ArrayList
import java.util.HashMap

fun reads(list: ArrayList<String>, map: MutableMap<String, MutableList<Int>>,
          hash: HashMap<String, MutableList<Int>>) {
    val a: String = list[0]
    val b: String = list.get(0)
    val c: String = list.iterator().next()
    list.get(0).length
    map.computeIfAbsent("a") { mutableListOf() }.add(1)
    hash.computeIfAbsent("a") { mutableListOf() }.add(1)
}

class Strict : ArrayList<String>() {
    init { add(null) } //~ K12002
}

class Nullable : ArrayList<String?>() {
    init { add(null) }
}
