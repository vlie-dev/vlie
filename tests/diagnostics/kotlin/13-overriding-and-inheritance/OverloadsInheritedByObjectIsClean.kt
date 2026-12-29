//! tests: K13006 type-parameter-bounds
//! varies: one interface gives both overloads a body, and they differ in the bounds of their type parameters.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=82665cb6af4fc116
interface Builder {
    fun <T : Number> put(value: T): Int = value.toInt()

    fun <T : CharSequence> put(value: T): Int = value.length
}

object Default : Builder

val total: Int = Default.put(1) + Default.put("a")
