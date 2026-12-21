interface A
interface B
class C : A, B

fun p(x: A) {}
fun p(x: B) {}

fun call(c: C) {
    p(c)
 // ^^^^ K06008
}
