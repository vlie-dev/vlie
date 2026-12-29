//! verdict: kotlinc 2.4.20 accept h=c6752cce22cf5689 UNUSED_EXPRESSION@43:37
//! tests: K17001 branch-takes-declared-type
//! tests: K17005 branch-takes-declared-type
//! expect: none
// A branching expression has the declared type of the read that gives its
// value, so a use that takes that type needs no smart cast.
class Holder(var name: String?, var value: Any?, var any: Any)

fun acceptNullable(text: String?) {
    println(text)
}

fun acceptAny(value: Any) {
    println(value)
}

fun arguments(holder: Holder, flag: Boolean, count: Int) {
    if (holder.name != null) {
        acceptNullable(if (flag) holder.name else "fallback")
        acceptNullable(if (flag) { holder.name } else { "fallback" })
        acceptNullable(
            when (count) {
                0 -> "none"
                1 -> holder.name
                else -> "many"
            },
        )
        acceptNullable(try { holder.name } catch (e: IllegalStateException) { e.message })
        acceptNullable(holder.name ?: "fallback")
        acceptAny(holder.name!!)
        println("" + (if (flag) holder.name else "fallback"))
    }
}

fun typeTests(holder: Holder, flag: Boolean) {
    if (holder.value is String) {
        val kept: Any? = if (flag) holder.value else "fallback"
        println(kept)
        println(if (flag) holder.value else "fallback")
        acceptAny(holder.value ?: 1)
        acceptAny(holder.value!!)
        println("" + holder.value)
        if (flag) holder.value else null
        holder.value
    }
    if (holder.any is String) {
        acceptAny(if (flag) holder.any else "fallback")
    }
}

fun results(holder: Holder, flag: Boolean): String? {
    if (holder.name != null) {
        val block: () -> String? = { holder.name }
        val branch: () -> String? = { if (flag) holder.name else "fallback" }
        println("$block $branch")
        return if (flag) holder.name else "fallback"
    }
    return null
}

fun capturedLocal(start: String?, flag: Boolean) {
    var name = start
    val clear = { name = null }
    if (name != null) {
        acceptNullable(if (flag) name else "fallback")
        acceptNullable(if (flag) { name } else { "fallback" })
    }
    clear()
}
