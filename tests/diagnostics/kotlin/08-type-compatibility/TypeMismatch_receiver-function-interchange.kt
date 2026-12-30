//! tests: K08001 receiver-function-interchange
//! verdict: kotlinc 2.4.20 reject h=22c7562ed567d2e6 INITIALIZER_TYPE_MISMATCH@35:17 INITIALIZER_TYPE_MISMATCH@49:37
// `A.(B) -> C` and `(A, B) -> C` are one type, so a value of either is a
// value of the other and infers its type variables; the receiver still has to
// be the first parameter.
fun apply(f: String.(Int) -> String) = "x".f(1)
val plain: (String, Int) -> String = { s, n -> s.repeat(n) }
val r = apply(plain)
val ext: String.(Int) -> String = plain
val back: (String, Int) -> String = ext

fun <T> fromExtension(f: String.(Int) -> T): T = "x".f(1)
fun <T> fromPlain(f: (String, Int) -> T): T = f("x", 1)
val a: String = fromExtension(plain)
val b: String = fromPlain(ext)

fun <A, B> both(f: A.(B) -> Unit, a: A, b: B): A = a
fun <A, B> flat(f: (A, B) -> Unit, a: A, b: B): A = a
val unitPlain: (String, Int) -> Unit = { _, _ -> }
val unitExtension: String.(Int) -> Unit = unitPlain
val c: String = both(unitPlain, "x", 1)
val d: String = flat(unitExtension, "x", 1)

fun <A> receiverOf(f: A.(Int) -> String): A = TODO()
fun <A> firstOf(f: (A, Int) -> String): A = TODO()
val e: Int = receiverOf(plain).length
val g: Int = firstOf(ext).length

class Holder<T>(val t: T)
fun <T> unwrap(b: Holder<String.(Int) -> T>): T = TODO()
val held: Holder<(String, Int) -> String> = Holder(plain)
val j: String = unwrap(held)
// Nothing but the invariant argument says what `T` is here.
val unwrapped = unwrap(held)
val nested: Int = unwrapped //~ K08001
val k: List<String.(Int) -> String> = listOf(plain)
val l: List<(String, Int) -> String> = listOf(ext, plain)

fun <T> suspended(f: suspend String.(Int) -> T): T = TODO()
val suspendPlain: suspend (String, Int) -> String = { s, n -> s.repeat(n) }
val suspendExtension: suspend String.(Int) -> String = suspendPlain
val suspendBack: suspend (String, Int) -> String = suspendExtension
val m: String = suspended(suspendPlain)
// A plain function value converts to `suspend` as an argument.
val converted: Int = suspended(plain).length
fun <T> suspendedPlain(f: suspend (String, Int) -> T): T = TODO()
val o: Int = suspendedPlain(ext).length

val mismatched: Int.(Int) -> String = plain //~ K08001
