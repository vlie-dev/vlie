//! verdict: kotlinc 2.4.20 reject h=0d92cd8663b84170 UNSAFE_CALL@13:6 INITIALIZER_TYPE_MISMATCH@15:19 UNSAFE_CALL@21:6 UNSAFE_CALL@23:26 UNSAFE_CALL@26:6
//! tests: K12001 nullable-type-variable-occurrence-stays-nullable
//! tests: K12004 nullable-type-variable-occurrence-stays-nullable
class Box<T>(val value: T)

fun <T> f(): T? = null
fun <T> boxed(x: T): Box<T?> = Box<T?>(x)
fun <T> consume(x: T, block: (T?) -> Unit) {}
fun <T> array(x: T): Array<T?>? = null

fun explicit() {
    val a = f<String>()
    a.length
//~^ K12004
    val s: String = f<String>()
                 // ^ K12001
}

fun nested() {
    val b = boxed("x").value
    b.length
//~^ K12004
    consume("x") { p -> p.length }
                     // ^ K12004
    val c = array("x")!![0]
    c.length
//~^ K12004
}
