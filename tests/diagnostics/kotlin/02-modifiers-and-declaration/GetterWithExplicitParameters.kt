//! tests: K02018 code-after-the-fault
//! tests: K02018 comment-only
//! verdict: kotlinc 2.4.20 reject h=6482f4d5933da40b MUST_BE_INITIALIZED_OR_BE_ABSTRACT@7:5 SYNTAX@7:24 SYNTAX@7:34 SYNTAX@7:34 SYNTAX@8:26
// A getter takes no parameter, whatever stands between its parentheses. A
// comment there is no parameter.
class Getters {
    val named: Int get(value: Int) = 1 //~ K02018 parameter
    val literal: Int get(1) = 1 //~ K02018 no-parameter
    val commented: Int get(/* nothing */) = 1
    val plain: Int get() = 1
}
