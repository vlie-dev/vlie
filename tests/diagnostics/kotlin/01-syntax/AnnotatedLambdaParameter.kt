//! verdict: kotlinc 2.5.0 reject h=b844efde064553c7 UNRESOLVED_REFERENCE@3:26 SYNTAX@3:27
// An annotation begins an expression of the lambda's body, never a parameter.
val l = { @Suppress("x") q: Int -> q } //~ K01038
