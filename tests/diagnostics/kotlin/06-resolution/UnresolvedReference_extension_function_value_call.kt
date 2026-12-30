//! tests: K06004 extension-function-value-call
//! verdict: kotlinc 2.4.20 reject h=c3c08737203aa803 UNRESOLVED_REFERENCE@12:22 UNRESOLVED_REFERENCE@17:22
// A value of a function type with a receiver is called through a receiver or
// with it as the first argument. A value of any other type takes none.
val ext: String.(Int) -> Int = { n -> length + n }
val anonymous = fun String.(n: Int): Int { return length + n }
val plain: (String, Int) -> Int = { s, n -> s.length + n }

val through: Int = "a".ext(1)
val first: Int = ext("a", 1)
val throughAnonymous: Int = "a".anonymous(1)
val noReceiver = "a".plain(1) //~ K06004

class Op { operator fun invoke(n: Int): Int = n }
val op = Op()
val called: Int = op(1)
val opReceiver = "a".op(1) //~ K06004

class Holder(val handler: String.(Int) -> Int) {
    fun use(): Int = "a".handler(1) + handler("a", 2)
}
fun outside(h: Holder): Int = with(h) { "a".handler(1) }
fun implicit(): Int = with("a") { ext(2) }

// An extension property of the receiver is nearer than a value it is passed to.
val both: Int.() -> Int = { 10 }
val Int.both: () -> String get() = { "B" }
val property: String = 5.both()

// A member extension `invoke` calls a property of the class.
class Members {
    val number: Int = 1
    operator fun Int.invoke(): String = "i"
    fun use(): String = number() + this.number()
}
