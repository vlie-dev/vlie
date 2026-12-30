//! tests: K06004 mapped-properties-in-java-subclass-bodies
//! verdict: kotlinc 2.4.20 reject h=bb9f358a2525ad03 INITIALIZER_TYPE_MISMATCH@8:26 INITIALIZER_TYPE_MISMATCH@19:25 UNRESOLVED_REFERENCE@21:26 INITIALIZER_TYPE_MISMATCH@27:25
// A source subclass of a Java class reads the properties of its mapped Kotlin
// class by their bare names, with the type arguments its clause states.
class Names : java.util.ArrayList<String>() {
    fun count(): Int = size
    fun wrong() {
        val text: String = size //~ K08001
    }
}

open class Table : java.util.HashMap<Int, String>()

class Index : Table() {
    fun count(): Int = size
    fun firstKey(): Int = keys.first()
    fun firstValue(): String = values.first()
    fun wrong() {
        val key: String = keys.first() //~ K08001
    }
    fun missing(): Int = length //~ K06004
}

class Failure : Exception("x") {
    fun report(): Runnable = Runnable { println(message) }
    fun wrong() {
        val number: Int = message //~ K08001
    }
}

val anonymous = object : RuntimeException("x") {
    fun text(): String? = message
}
