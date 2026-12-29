//! verdict: kotlinc 2.4.20 accept h=80d958ef62cee6f9
//! tests: K17001 receiver-takes-declared-type
//! tests: K17005 receiver-takes-declared-type
//! expect: none
// An extension that takes the declared type of a receiver needs no smart
// cast of it, and neither does a member that the declared type has.
class Holder(var name: String?, var value: Any?, var list: List<Int>?)

fun String?.orBlank(): String = this ?: ""

val String?.size: Int get() = orBlank().length

operator fun String?.times(count: Int): String = orBlank().repeat(count)

fun members(holder: Holder) {
    if (holder.name != null) {
        println(holder.name.orBlank())
        println(holder.name.isNullOrEmpty())
        println(holder.name.toString())
        println(holder.name.size)
        println(holder.name * 2)
        println(holder.name + "x")
        println(holder.name to 1)
        println(holder.name.let { it.orBlank() })
        with(holder.name) { println(this.orBlank()) }
    }
    if (holder.value is String) {
        println(holder.value.toString())
        println(holder.value.let { it })
    }
    if (holder.list != null) {
        println(holder.list.orEmpty())
        for (item in holder.list) println(item + 1)
    }
}

fun capturedLocals(start: String?, given: Any) {
    var name = start
    val clear = { name = null }
    if (name != null) {
        println(name.orBlank())
        println(name.let { it.orBlank() })
    }
    var value = given
    val reset = { value = 1 }
    if (value is String) {
        println(value.toString())
        println(value.hashCode())
        println(value.let { it })
    }
    clear()
    reset()
}
