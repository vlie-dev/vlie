//! tests: K06004 mapped-members-through-kotlin-exception-class
//! verdict: kotlinc 2.4.20 reject h=f6a8d9ed6c461c0e UNRESOLVED_REFERENCE@11:31 INITIALIZER_TYPE_MISMATCH@21:20 UNRESOLVED_REFERENCE@22:18
// A mapped type's properties are inherited through source classes:
// a bare `message` reads `Throwable.message` in `Sub` and in `Direct`.
open class Failure(val code: Int) : RuntimeException("x")

class Sub : Failure(1) {
    fun text(): String = "$message"
    fun own(): String? = message
    fun origin(): Throwable? = cause
    fun missing(): String = "$nothing" //~ K06004
}

class Direct : RuntimeException("x") {
    fun text(): String = "$message"
}

fun read(e: Sub) {
    val message: String? = e.message
    val cause: Throwable? = e.cause
    val wrong: Int = e.message //~ K08001
    val none = e.nothing //~ K06004
}
