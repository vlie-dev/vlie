//! tests: K22006 companion-and-function-alias-covered
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=e63fbb7d1a40d3a7
// ===== file: JavaItems.java =====
public class JavaItems {
    public static Item current() { return null; }
}
// ===== file: Use.kt =====
sealed interface Root
class Host {
    companion object : Root
}
object Other : Root

typealias AnyFn = () -> Any?
typealias SuspendAnyFn = suspend () -> Any?

sealed interface Handler
class FnHandler : Handler, () -> Any? {
    override fun invoke(): Any? = null
}
class SuspendHandler : Handler, suspend () -> Any? {
    override suspend fun invoke(): Any? = null
}
class PlainHandler : Handler

sealed interface Item
class First : Item
class Second : Item

fun companionExpression(r: Root): Int = when (r) {
    Host -> 1
    Other -> 2
}

fun companionDefiniteAssignment(r: Root): Int {
    val result: Int
    when (r) {
        Host -> result = 1
        Other -> result = 2
    }
    return result
}

fun functionAlias(h: Handler): Int = when (h) {
    is AnyFn -> 1
    is SuspendAnyFn -> 2
    is PlainHandler -> 3
}

fun negatedFunctionAlias(h: Handler): Int = when (h) {
    is FnHandler -> 1
    !is AnyFn -> 2
}

fun flexibleExclusion(): Int {
    val item = JavaItems.current()
    if (item is Second) return 0
    return when (item) {
        is First -> 1
        null -> 2
    }
}
