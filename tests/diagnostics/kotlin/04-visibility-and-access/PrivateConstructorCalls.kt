//! verdict: kotlinc 2.4.20 reject h=259386ff0b51d1e4 INVISIBLE_REFERENCE@8:17 INVISIBLE_REFERENCE@9:24 INVISIBLE_REFERENCE@11:5 INVISIBLE_REFERENCE@13:5
class Hidden private constructor(val s: String)
class Mixed internal constructor(val n: Int) { private constructor(s: String) : this(1) }
open class Base private constructor(val n: Int) {
    class Inside : Base(1)
    companion object { fun make() = Base(1) }
}
class Outside : Base(1) //~ K04002 supertype-call
val literal = object : Base(1) {} //~ K04002 object-literal
fun use() {
    Hidden("x") //~ K04002 only-constructor
    Mixed(1)
    Mixed("x") //~ K04002 the-one-that-takes-the-argument
}
