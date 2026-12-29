//! verdict: kotlinc 2.4.20 accept h=9913cf22ce6bbb92
//! tests: K17001 local-callable-takes-declared-type
//! expect: none
// A local function, a value of a function type and a local extension or
// operator take an argument by its declared type, as any other function does.
class Holder(var name: String?, val action: (String?) -> Int)

fun functions(holder: Holder) {
    fun take(text: String?): Int = text.hashCode()

    fun skip(count: Int = 1, text: String?): Int = count + text.hashCode()
    if (holder.name != null) {
        println(take(holder.name))
        println(skip(text = holder.name))
        println(object { fun run() = if (holder.name != null) take(holder.name) else 0 })
    }
}

fun values(holder: Holder) {
    val value: (String?) -> Int = { it.hashCode() }
    val extension: String.(String?) -> Int = { length + it.hashCode() }
    if (holder.name != null) {
        println(value(holder.name))
        println(value.invoke(holder.name))
        println(holder.action(holder.name))
        println("a".extension(holder.name))
        println(extension("a", holder.name))
    }
}

fun extensions(holder: Holder, builder: StringBuilder) {
    fun String.join(text: String?): Int = length + text.hashCode()

    operator fun String.minus(text: String?): Int = length - text.hashCode()

    operator fun StringBuilder.plusAssign(text: String?) {
        append(text)
    }

    operator fun StringBuilder.set(index: Int, text: String?) {
        insert(index, text)
    }
    if (holder.name != null) {
        println("a".join(holder.name))
        with("a") { println(join(holder.name)) }
        println("a" - holder.name)
        builder += holder.name
        builder[0] = holder.name
    }
}
