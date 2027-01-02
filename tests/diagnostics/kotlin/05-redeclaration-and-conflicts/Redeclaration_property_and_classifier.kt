//! verdict: kotlinc 2.5.0 reject h=31ce618d45c94c23 REDECLARATION@3:5 REDECLARATION@5:7 REDECLARATION@9:9 REDECLARATION@11:12
//! tests: K05001 property-and-classifier
val Top = 1
 // ^^^ K05001
class Top
   // ^^^ K05001

class Owner {
    val Nested = 1
     // ^^^^^^ K05001
    object Nested
        // ^^^^^^ K05001

    val Int.Extension get() = 1
    class Extension

    fun Function(x: Int) {}
    class Function
}
