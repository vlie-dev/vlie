//! verdict: kotlinc 2.5.0 reject h=e37972ec8c698645 ASSIGN_OPERATOR_AMBIGUITY@37:12 INITIALIZER_TYPE_MISMATCH@41:14 UNRESOLVED_REFERENCE@41:18
interface A
interface B
class C : A, B

fun pick(x: Any) {}
fun <T : A> pick(x: T) {}
fun <T : B> pick(x: T) {}

fun testPick(c: C) {
    pick(c)
}

class Cents

class Money {
    operator fun plus(n: Int): Cents = Cents()
}

class Wallet {
    operator fun get(i: Int): Money = Money()
    operator fun set(i: Int, v: Cents) {}
}

fun testWallet(w: Wallet) {
    w[0] += 1
}

class Both {
    operator fun plus(n: Int): Both = this
    operator fun plusAssign(n: Int) {}
}

class Box(var ppa: Both)

fun testSafe(b: Box?) {
    b?.ppa += 10 //~ K06008
}

fun <T> testUnboundedIt() {
    val x: T = { it } //~ K06004
}

class GenBox<T>(val value: T) {
    operator fun <R> plus(n: Int): GenBox<R> = error("")
}

fun testGenericCompoundAssign(init: GenBox<String>) {
    var b = init
    b += 1
}
