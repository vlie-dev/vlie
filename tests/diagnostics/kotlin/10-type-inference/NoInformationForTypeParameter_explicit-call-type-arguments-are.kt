//! verdict: kotlinc 2.4.20 accept h=a294723e9aab55f0
//! tests: K10003 explicit-call-type-arguments-are
//! expect: none
fun <T> none(): List<T> = emptyList()

fun <T> make(defaultValue: T, getter: (T) -> T): List<T> = emptyList()

class Holder {
    fun <R> read(): R? = null
}

fun written(): Int = none<String>().first().length

fun nullableWitness(next: () -> String?): List<String?> = make<String?>(null, { _ -> next() })

fun trailingLambda(): Int = make<Int>(1) { it + 1 }.size

fun member(holder: Holder): String? = holder.read<String>()

fun safeMember(holder: Holder?): String? = holder?.read<String>()

fun underscore(): List<Int> = listOf<_>(1)

class Suite {
    class Nested {
        fun <T> flow(getter: () -> T?): List<T?> = make<T?>(null, { _ -> getter() })
    }
}

class Box<T>(val value: T)

fun construction(): String = Box<String>("a").value
