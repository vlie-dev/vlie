//! tests: K06004 functions-take-no-part-in-name-reads
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=58c42771201a7658
val names: List<Int> = listOf(1)

object Registry {
    val count: Int = 1
}

class Outer {
    fun names() {}

    class Nested {
        fun read() = names.all { it > 0 }
    }
}

class Holder {
    fun Registry() {}

    fun classifier() = Registry.count.plus(1)

    fun limit() {}

    fun extensionProperty() = limit.plus(1)
}

val Holder.limit: Int get() = 1

fun localFunction(): Boolean {
    fun names() {}
    return names.all { it > 0 }
}

fun receiver(outer: Outer): Boolean = with(outer) { names.all { it > 0 } }
