package p

class Alpha
class Box<T>(var value: T)

fun <T> boxOf(x: T): Box<T> = Box(x)
fun <U> same(a: U, b: Box<U>): U = a
fun <U> sameNested(a: U, b: Box<Box<U>>): U = a
fun acceptAnyBox(b: Box<Any>) {}

fun test(a: Alpha) {
    same(a, boxOf(a))
    sameNested(a, boxOf(boxOf(a)))
    acceptAnyBox(boxOf("hi"))
}
