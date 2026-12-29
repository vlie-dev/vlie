//! tests: K10006 lambda-receivers-and-implicit-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d1561c875c8e537e
class Scope {
    val size: Int = 1
    fun add(n: Int) {}
}

fun build(block: Scope.() -> Unit): Scope = Scope().apply(block)

fun <T : Any> T?.orFail(): T = this ?: throw IllegalStateException()

fun <T : Any> List<T?>.known(): List<T> = filterNotNull()

fun use(name: String?, names: List<String?>): Int {
    val scope = build {
        add(size)
        this.add(this@build.size)
        listOf(1, 2).forEach { add(it) }
    }
    val length: Int = name.orFail().length
    val total: Int = names.known().map { it.length }.sum()
    name?.let { println(it.length) }
    return scope.size + length + total
}
