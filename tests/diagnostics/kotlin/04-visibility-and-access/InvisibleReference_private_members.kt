//! tests: K04002 private-members
//! verdict: kotlinc 2.4.20 reject h=d19a89f4be3d74de INVISIBLE_REFERENCE@14:7 INVISIBLE_REFERENCE@16:12 INVISIBLE_REFERENCE@18:12
// A private member is visible inside the class that declares it, whatever
// file it is in, and is reported once, at its name.
class A {
    private fun hidden(): Int = 1
    private val value = 1
    private class N
    private companion object { val shared = 1 }
    class Inside { fun use(a: A) = a.hidden() + a.value + shared }
}
fun make() = A()
fun use(a: A) {
    a.hidden()
   // ^^^^^^ K04002
    make().hidden()
        // ^^^^^^ K04002
    make().value
        // ^^^^^ K04002
}
