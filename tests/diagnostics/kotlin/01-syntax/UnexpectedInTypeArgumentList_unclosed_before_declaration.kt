//! verdict: kotlinc 2.4.20 reject h=3ac287bcef2b7ba6 MUST_BE_INITIALIZED@3:1 SYNTAX@3:23
// The declaration on the next line shows where the list ends.
val unclosed: List<Int //~ K01030 unclosed-before-declaration
val next = 1
