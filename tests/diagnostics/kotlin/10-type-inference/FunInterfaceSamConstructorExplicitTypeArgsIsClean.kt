//! expect: none
fun interface Mapper<T> {
    fun map(x: T): T
}

fun useMapper(): String {
    val m = Mapper<String> { it }
    return m.map("ok")
}
