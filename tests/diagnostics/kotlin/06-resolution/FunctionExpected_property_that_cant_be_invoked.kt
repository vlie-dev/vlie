//! verdict: kotlinc 2.5.0 reject h=c1f8f860dd6bd7ed FUNCTION_EXPECTED@8:7
//! tests: K06007 property-that-cant-be-invoked
package p

class Box(val size: Int)

fun use(b: Box) {
    b.size()
    //~^ K06007
}
