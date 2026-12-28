//! verdict: kotlinc 2.4.20 reject h=5d5c14100eea3d29 INITIALIZER_TYPE_MISMATCH@8:26 UNRESOLVED_REFERENCE@10:21 INITIALIZER_TYPE_MISMATCH@15:23 ABSTRACT_MEMBER_NOT_IMPLEMENTED@24:1
// A nested mapped Java class has a mapped Kotlin class too: `Map.Entry` is
// `MutableMap.MutableEntry`, whose properties a subclass reads bare.
class Pair : java.util.AbstractMap.SimpleEntry<String, Int>("a", 1) {
    fun name(): String = key
    fun number(): Int = value
    fun wrong() {
        val text: String = value //~ K08001
    }
    fun missing() = keys //~ K06004
}

fun read(pair: Pair) {
    val name: String = pair.key
    val wrong: String = pair.value //~ K08001
}

// The Java superclass implements the mapped members by its getters. A class
// that names only the Java interface still has them to implement.
class Simple : java.util.AbstractMap.SimpleImmutableEntry<String, Int>("a", 1) {
    fun name(): String = key
}

class Bare : java.util.Map.Entry<String, Int> //~ K13005
