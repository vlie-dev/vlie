//! verdict: kotlinc 2.4.20 reject h=8e77bfd3fcf8d0a8 UNSAFE_CALL@8:19 UNSAFE_CALL@9:19 UNSAFE_CALL@11:22 UNSAFE_CALL@12:22
class Subject
interface Dispatcher {
    val Subject.action: () -> Int
    val Subject.value: Int
}
fun unsafe(d: Dispatcher?, s: Subject) = with(d) {
    val a: Int = s.action() //~ K12004
    val b: Int = s.value //~ K12004
    with(s) {
        val c: Int = action() //~ K12004
        val e: Int = value //~ K12004
    }
}
