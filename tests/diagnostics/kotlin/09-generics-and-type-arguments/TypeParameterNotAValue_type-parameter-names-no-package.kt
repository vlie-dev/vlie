//! tests: K09016 type-parameter-names-no-package
//! verdict: kotlinc 2.5.0 reject h=91b28f03e126bed0 TYPE_PARAMETER_ON_LHS_OF_DOT@11:26 UNRESOLVED_REFERENCE@11:28 UNRESOLVED_REFERENCE@13:25 UNRESOLVED_REFERENCE@15:29 TYPE_PARAMETER_ON_LHS_OF_DOT@19:27 UNRESOLVED_REFERENCE@19:29
// ===== file: lib.kt =====
package p

fun helper(): Int = 1
// ===== file: main.kt =====
package q

class User<p, z> {
    val noPackage: Any = z.helper()
                      // ^ K09016
    val absent: Any = p.missing()
                   // ^^^^^^^^^^^ K06004
    val absentRead: Any = p.missing
                         // ^^^^^^^ K06004
}

fun <z> function(): Any = z.helper()
                       // ^ K09016
