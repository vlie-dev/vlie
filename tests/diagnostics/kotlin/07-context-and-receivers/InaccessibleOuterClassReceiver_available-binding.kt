//! tests: K07004 file-binding
//! tests: K07004 companion-binding
//! tests: K07004 implicit-receiver-binding
//! tests: K07004 extension-receiver-binding
//! tests: K07004 object-singleton-binding
//! tests: K07004 available-binding
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1ad94ef6e90d9bc3
val top = 1
fun callee() = 1

class Outer {
    val top = 2
    fun callee() = 2
    val a = 1
    val b = 2
    val e = 3
    val length = 4
    val shared = 5

    companion object {
        val shared = 6
    }

    class Nested(a: Int) {
        val copy = a
        fun fromFile() = top + callee()
        fun fromCompanion() = shared
        fun given(o: Outer) = with(o) { a + b }
        fun String.received() = length
        fun applied(s: String) = s.run { length }
        fun bound(pairs: List<Pair<Int, Int>>) {
            for (a in 1..2) println(a)
            for ((a, b) in pairs) println(a + b)
            try {
                println(1)
            } catch (e: Exception) {
                println(e)
            }
            when (val b = pairs.size) {
                0 -> println(b)
            }
            val add = fun(a: Int, b: Int) = a + b
            println(add(1, 2))
            pairs.forEach { (a, b) -> println(a + b) }
        }
        var set = 0
            set(b) {
                field = b
            }
    }
}

object Single {
    val value = 1

    class Nested {
        fun f() = value
    }
}
