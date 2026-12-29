//! tests: K15001 enclosing-element-opt-in
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4ff606e55b0afed7
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
fun quote(name: String): String = "[$name]"

fun onReturn(name: String): String {
    @OptIn(InternalApi::class)
    return quote(name)
}

fun onLocalVariable(name: String): Int {
    @OptIn(InternalApi::class)
    val quoted = quote(name)
    return quoted.length
}

fun onLoop(names: List<String>) {
    @OptIn(InternalApi::class)
    for (name in names) {
        quote(name)
    }
}

fun onArgument(name: String): String = name.plus(
    @OptIn(InternalApi::class)
    quote(name)
)

fun onLocalFunction(name: String): String {
    @OptIn(InternalApi::class)
    fun local() = quote(name)
    return local()
}

class Table(val name: String) {
    val quotedName: String
        @OptIn(InternalApi::class)
        get() = quote(name)
}
