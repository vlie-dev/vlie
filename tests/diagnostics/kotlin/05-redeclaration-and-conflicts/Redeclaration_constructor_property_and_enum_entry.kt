//! verdict: kotlinc 2.5.0 reject h=89bb39479e7d4735 REDECLARATION@3:23 REDECLARATION@5:9 REDECLARATION@11:5 REDECLARATION@15:9
//! tests: K05001 constructor-property-and-enum-entry
class Constructor(val property: Int, parameter: Int) {
                   // ^^^^^^^^ K05001
    val property = 1
     // ^^^^^^^^ K05001
    val parameter = parameter
}

enum class Kind {
    Entry,
 // ^^^^^ K05001
    Companion1;

    val Entry = 1
     // ^^^^^ K05001

    companion object {
        val Companion1 = 1
    }
}
