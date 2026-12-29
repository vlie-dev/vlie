//! tests: K15001 enclosing-element-opt-in
//! varies: the element that opts in is a parameter, a constructor or a value.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=fbaba14d6f37324c
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
fun quote(name: String): String = "[$name]"

class Parameter(
    @property:OptIn(InternalApi::class) val name: String,
    @OptIn(InternalApi::class) val quoted: String = quote(name),
)

class Constructor @OptIn(InternalApi::class) constructor(val quoted: String = quote("a")) {
    @OptIn(InternalApi::class)
    constructor(first: String, second: String) : this(quote(first) + second)
}

@OptIn(InternalApi::class)
val topLevel = quote("b")

fun onLambda(names: List<String>): List<String> = names.map(
    @OptIn(InternalApi::class) { name -> quote(name) },
)

fun onBranch(name: String): String =
    if (name.isEmpty()) name else @OptIn(InternalApi::class) quote(name)

fun onLocalClass(name: String): String {
    @OptIn(InternalApi::class)
    class Local {
        fun text() = quote(name)
    }
    return Local().text()
}
