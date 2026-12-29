//! tests: K06007 values-whose-invoke-takes-no-lambda-hide-no-function
//! verdict: kotlinc 2.4.20 reject h=1db0444a55d4d81a NONE_APPLICABLE@43:5
// A value hides no function of its name when none of its `invoke`s takes
// the call, and it is the callee when one does.
package plain
class U { val parameters = mutableListOf<String>() }
class V { fun note() {} }
class Counter { operator fun invoke(count: Int) {} }
class Handler { operator fun invoke(block: U.() -> Unit) {} }
class Named
operator fun Named.invoke(block: U.() -> Unit) {}
class Tag
operator fun Tag.invoke(count: Int) {}
class Sized { operator fun invoke(size: Int, block: V.() -> Unit) {} }
class Guarded { private operator fun invoke(block: V.() -> Unit) {} }
class Request {
    val url: String = ""
    val send: Counter = Counter()
}
fun Request.url(block: U.() -> Unit) {}
fun Request.send(block: U.() -> Unit) {}
fun path(block: U.() -> Unit) {}
fun path(size: String, block: U.() -> Unit) {}
fun own(url: Counter) { Request().run { url { parameters.add("a") } } }
fun written(request: Request) {
    request.url { parameters.add("a") }
    request.send { parameters.add("a") }
}
fun outer(path: String) { path { parameters.add(path) } }
fun inapplicable(path: Counter) { path { parameters.add("a") } }
fun argument(path: Sized) { path("a") { parameters.add("a") } }
fun sized(path: Sized) { path(1) { note() } }
fun inaccessible(path: Guarded) { path { parameters.add("a") } }
fun member(path: Handler) { path { parameters.add("a") } }
fun extension(path: Named) { path { parameters.add("a") } }
fun unfit(path: Tag) { path { parameters.add("a") } }
class Dsl {
    operator fun String.invoke(block: V.() -> Unit) {}
    fun use(path: String) { path { note() } }
}
// No function of the name, so the value's `invoke` judges the call.
fun miss(other: String) {
    other { }
 // ^^^^^^^^^ K06007
}
