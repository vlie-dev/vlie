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
