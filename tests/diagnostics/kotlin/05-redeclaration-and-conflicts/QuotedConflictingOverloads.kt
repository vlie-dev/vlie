//! verdict: kotlinc 2.4.20 reject h=ed0ce83f18123d9c CONFLICTING_OVERLOADS@4:5 CONFLICTING_OVERLOADS@6:5
// Backticks don't change a function's name.
class Box {
    fun take(x: Int) {}
//      ^^^^ K05003 quoted-member-overload
    fun `take`(x: Int) {}
//      ^^^^^^ K05003 quoted-member-overload
}
