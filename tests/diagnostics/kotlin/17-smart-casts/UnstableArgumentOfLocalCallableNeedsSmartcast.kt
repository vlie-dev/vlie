//! verdict: kotlinc 2.4.20 reject h=3bd7cf5f55e43b7b SMARTCAST_IMPOSSIBLE@11:22 SMARTCAST_IMPOSSIBLE@12:29 SMARTCAST_IMPOSSIBLE@20:23 SMARTCAST_IMPOSSIBLE@21:30 SMARTCAST_IMPOSSIBLE@22:31 SMARTCAST_IMPOSSIBLE@23:31 SMARTCAST_IMPOSSIBLE@24:32 SMARTCAST_IMPOSSIBLE@42:26 SMARTCAST_IMPOSSIBLE@43:34 SMARTCAST_IMPOSSIBLE@44:23 SMARTCAST_IMPOSSIBLE@45:20 SMARTCAST_IMPOSSIBLE@46:24
// A local function, a value of a function type and a local extension or
// operator that takes no null needs the smart cast.
class Holder(var name: String?, val action: (String) -> Int)

fun functions(holder: Holder) {
    fun take(text: String): Int = text.length

    fun skip(count: Int = 1, text: String): Int = count + text.length
    if (holder.name != null) {
        println(take(holder.name)) //~ K17001 local-callable-needs-smartcast
        println(skip(text = holder.name)) //~ K17001 local-callable-needs-smartcast
    }
}

fun values(holder: Holder) {
    val value: (String) -> Int = { it.length }
    val extension: String.(String) -> Int = { length + it.length }
    if (holder.name != null) {
        println(value(holder.name)) //~ K17001 local-callable-needs-smartcast
        println(value.invoke(holder.name)) //~ K17001 local-callable-needs-smartcast
        println(holder.action(holder.name)) //~ K17001 local-callable-needs-smartcast
        println("a".extension(holder.name)) //~ K17001 local-callable-needs-smartcast
        println(extension("a", holder.name)) //~ K17001 local-callable-needs-smartcast
    }
}

fun extensions(holder: Holder, builder: StringBuilder) {
    fun String.join(text: String): Int = length + text.length

    operator fun String.minus(text: String): Int = length - text.length

    operator fun StringBuilder.minusAssign(text: String) {
        append(text)
    }

    operator fun StringBuilder.set(index: String, text: String) {
        append(index)
        append(text)
    }
    if (holder.name != null) {
        println("a".join(holder.name)) //~ K17001 local-callable-needs-smartcast
        with("a") { println(join(holder.name)) } //~ K17001 local-callable-needs-smartcast
        println("a" - holder.name) //~ K17001 local-callable-needs-smartcast
        builder -= holder.name //~ K17001 local-callable-needs-smartcast
        builder["a"] = holder.name //~ K17001 local-callable-needs-smartcast
    }
}
