//! verdict: kotlinc 2.4.20 accept h=81d806a22d67ae99
//! tests: K08001 nested-member-compatible
//! expect: none
class C {
    companion object {
        fun m() { val s: String = "x" }
    }
    class Nested {
        fun n() { val s: String = "x" }
    }
    inner class Inner {
        fun i() { val s: String = "x" }
    }
    object Named {
        fun o() { val s: String = "x" }
    }
    fun top() {
        val o = object { fun z() { val s: String = "x" } }
    }
    val p = object { fun w() { val s: String = "x" } }
}
val q = object { fun w() { val s: String = "x" } }

// A nested class reads its outer class's companion members unqualified.
class WithCompanion {
    companion object {
        const val LIMIT: Int = 3
        fun twice(n: Int): Int = n * 2
    }
    class Nested {
        fun read(): Int { val n: Int = twice(LIMIT); return n }
    }
}

// An inner class reads its outer instance as `this@Outer`.
class Outer(val name: String) {
    inner class Inner(val name: Int) {
        fun outerName(): String { val s: String = this@Outer.name; return s }
        fun ownName(): Int { val n: Int = this.name; return n }
    }
}

// An object expression's functions read the locals and parameters it
// captures with their declared types.
fun captures(prefix: String, count: Int): Int {
    val local: Long = 1L
    val o = object {
        fun text(): String { val s: String = prefix; return s }
        fun total(): Long { val n: Long = local + count; return n }
    }
    return o.text().length
}

// An object's functions call each other with each other's return types.
object Calls {
    fun first(): String = second().toString()
    fun second(): Int { val n: Int = third(); return n }
    private fun third(): Int = 3
}
fun objectExpressionCalls(): Int {
    val o = object {
        fun first(): String = second().toString()
        fun second(): Int = 2
    }
    val s: String = o.first()
    return s.length
}
