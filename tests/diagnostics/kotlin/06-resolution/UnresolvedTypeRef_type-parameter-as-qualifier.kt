//! tests: K06001 type-parameter-as-qualifier
//! verdict: kotlinc 2.5.0 reject h=e3c12acb4a6e2975 UNRESOLVED_REFERENCE@15:19 UNRESOLVED_REFERENCE@17:22 UNRESOLVED_REFERENCE@19:20 UNRESOLVED_REFERENCE@24:27
// ===== file: lib.kt =====
package p

class Helper
// ===== file: main.kt =====
package q

open class Base {
    class Nested
}

class User<p, z, X : Base> {
    val absent: p.Missing? = null
               // ^^^^^^^ K06001
    val noPackage: z.Helper? = null
                  // ^^^^^^ K06001
    val ofBound: X.Nested? = null
                // ^^^^^^ K06001
    val base: Base.Nested? = null
}

fun <z> function(value: z.Helper) {}
                       // ^^^^^^ K06001
