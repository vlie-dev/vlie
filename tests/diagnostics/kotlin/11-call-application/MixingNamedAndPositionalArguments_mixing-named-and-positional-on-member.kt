//! tests: K11007 mixing-named-and-positional-on-member
//! verdict: kotlinc 2.4.20 reject h=250881f064cb3d61 NO_VALUE_FOR_PARAMETER@6:9 MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@6:21
class C {
    fun f(a: Int, b: Int, c: Int) {}
    fun g() {
        f(1, c = 2, 3)
                 // ^ K11007
    }
}
