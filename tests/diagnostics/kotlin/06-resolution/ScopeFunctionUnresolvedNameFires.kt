//! verdict: kotlinc 2.4.20 reject h=58d59d54e63e8635 UNRESOLVED_REFERENCE@13:24 UNRESOLVED_REFERENCE@15:34 UNRESOLVED_REFERENCE@19:31 UNRESOLVED_REFERENCE@23:40
// Near miss for REQ-8373 and REQ-8484: a name that no receiver in the nested
// scope-function tower declares still reports K06004.

class Outer(val x: Int)
class Inner(val y: Int)

fun unresolvedInScopeChain(a: Outer, b: Inner) {
    with(a) {
        b.apply {
            val ok1: Int = x
            val ok2: Int = y
            val bad1 = missingInTower
//                     ^^^^^^^^^^^^^^ K06004 missing-in-receiver-tower
            val bad2 = this@with.missingOnOuter
//                     ^^^^^^^^^^^^^^^^^^^^^^^^ K06004 missing-on-labeled-receiver
            a.let {
                val ok3: Int = it.x
                val bad3 = it.missingOnIt
//                         ^^^^^^^^^^^^^^ K06004 missing-on-it
            }
            val obj = object {
                fun bad4() = this@with.missingInInnerClass
//                           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K06004 missing-on-labeled-outer-in-inner-class
            }
        }
    }
}
