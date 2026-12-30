//! verdict: kotlinc 2.4.20 reject h=0bb9ea4d7c812e85 MUST_BE_INITIALIZED@3:1 SYNTAX@3:23
// The declaration on the next line shows where the list ends.
val unclosed: List<Int //~ K01008 unclosed-before-declaration
val next = 1
