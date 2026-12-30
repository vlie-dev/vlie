//! verdict: kotlinc 2.5.0 reject h=3bca25abc89dcf56 SMARTCAST_IMPOSSIBLE@16:24 ARGUMENT_TYPE_MISMATCH@17:24 ARGUMENT_TYPE_MISMATCH@18:24 ARGUMENT_TYPE_MISMATCH@20:13 ARGUMENT_TYPE_MISMATCH@26:24 INITIALIZER_TYPE_MISMATCH@27:29 INITIALIZER_TYPE_MISMATCH@28:36 SMARTCAST_IMPOSSIBLE@30:17 ARGUMENT_TYPE_MISMATCH@33:24 ARGUMENT_TYPE_MISMATCH@39:20 ARGUMENT_TYPE_MISMATCH@40:20 ARGUMENT_TYPE_MISMATCH@41:20 INITIALIZER_TYPE_MISMATCH@42:28 SMARTCAST_IMPOSSIBLE@43:37 ARGUMENT_TYPE_MISMATCH@47:22 RETURN_TYPE_MISMATCH@53:16 ARGUMENT_TYPE_MISMATCH@62:20 ARGUMENT_TYPE_MISMATCH@67:24 ARGUMENT_TYPE_MISMATCH@77:20 ARGUMENT_TYPE_MISMATCH@82:24
// The declared type of the read that gives a branching expression its value
// doesn't satisfy these uses, whichever branch and block it stands in.
class Holder(var name: String?, var value: Any?, var any: Any, var count: Int?)

fun acceptNullable(text: String?) {
    println(text)
}

fun acceptText(text: String) {
    println(text)
}

fun typeTests(holder: Holder, flag: Boolean, count: Int) {
    if (holder.value is String) {
        acceptNullable(holder.value) //~ K17001 branch-needs-smartcast
        acceptNullable(if (flag) holder.value else "fallback") //~ K17001 branch-needs-smartcast
        acceptNullable(if (flag) { holder.value } else { "fallback" }) //~ K17001 branch-needs-smartcast
        acceptNullable(
            when (count) {
                0 -> "none"
                1 -> holder.value //~ K17001 branch-needs-smartcast
                else -> "many"
            },
        )
        acceptNullable(holder.value ?: "fallback") //~ K17001 branch-needs-smartcast
        val branch: String? = if (flag) holder.value else "fallback" //~ K17001 branch-needs-smartcast
        val read: String? = holder.value //~ K17001 branch-needs-smartcast
        println("$branch $read")
        println(holder.value!!.length) //~ K17001 branch-needs-smartcast
    }
    if (holder.any is String) {
        acceptNullable(if (flag) holder.any else "fallback") //~ K17001 branch-needs-smartcast
    }
}

fun nullTests(holder: Holder, flag: Boolean) {
    if (holder.name != null) {
        acceptText(if (flag) holder.name else "fallback") //~ K17001 branch-needs-smartcast
        acceptText(if (flag) { holder.name } else { "fallback" }) //~ K17001 branch-needs-smartcast
        acceptText(try { holder.name } catch (e: IllegalStateException) { "failed" }) //~ K17001 branch-needs-smartcast
        val branch: String = if (flag) holder.name else "fallback" //~ K17001 branch-needs-smartcast
        val block: () -> String = { holder.name } //~ K17001 branch-needs-smartcast
        println("$branch $block")
    }
    if (holder.count != null) {
        println(1 + (if (flag) holder.count else 2)) //~ K17001 branch-needs-smartcast
    }
}

fun result(holder: Holder, flag: Boolean): String? {
    if (holder.value is String) {
        return if (flag) holder.value else "fallback" //~ K17001 branch-needs-smartcast
    }
    return null
}

fun capturedLocals(start: String?, given: Any?, flag: Boolean) {
    var name: String? = start
    val clearName = { name = null }
    if (name != null) {
        acceptText(if (flag) name else "fallback") //~ K17005 branch-needs-smartcast
    }
    var value: Any? = given
    val clearValue = { value = null }
    if (value is String) {
        acceptNullable(if (flag) value else "fallback") //~ K17005 branch-needs-smartcast
    }
    clearName()
    clearValue()
}

fun capturedAliases(start: String?, given: Any?, flag: Boolean) {
    var name = start
    val clearName = { name = null }
    if (name != null) {
        acceptText(if (flag) name else "fallback") //~ K11003 alias-written-by-closure
    }
    var value = given
    val clearValue = { value = null }
    if (value is String) {
        acceptNullable(if (flag) value else "fallback") //~ K11003 alias-written-by-closure
    }
    clearName()
    clearValue()
}
