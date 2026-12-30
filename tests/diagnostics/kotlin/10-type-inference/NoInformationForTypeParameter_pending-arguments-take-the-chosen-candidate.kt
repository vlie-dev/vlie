//! tests: K10003 pending-arguments-take-the-chosen-candidate
//! verdict: kotlinc 2.4.20 accept h=b8b0f0b75faea000
//! expect: none
class App { fun get() = "" }

class Box<T> {
    constructor(init: T.() -> Unit)
    constructor(g: (Int, Int) -> Unit)
}

class Seeded<T> {
    constructor(seed: T, init: T.() -> Unit)
    constructor(seed: T, g: (Int, Int) -> Unit)
}

class Host {
    operator fun plus(init: App.() -> Unit) = this
    operator fun <T : CharSequence> plus(provider: () -> T) = this
}

fun widened(n: Long, init: App.() -> Unit) {}
fun widened(n: String, g: () -> Int) {}

fun spread(vararg n: Int, init: App.() -> Unit) {}
fun spread(vararg n: String, g: () -> Int) {}

fun nested(xs: List<String>, init: App.() -> Unit) {}
fun <T> nested(xs: List<Int>, provider: () -> T) {}

fun check(host: Host, numbers: IntArray) {
    Box<App> { get() }
    Seeded(App()) { get() }
    Seeded<App>(App()) { get() }
    host + { get() }
    widened(1) { get() }
    spread(*numbers) { get() }
    nested(emptyList()) { get() }
}
