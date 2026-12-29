//! tests: K00028 unclosed-expression
//! at: K06004@4:15 K00028@4:19 K01037@4:19
//! verdict: kotlinc 2.4.20 reject h=aa5ef730521ed25d UNRESOLVED_REFERENCE@4:15 SYNTAX@4:19
val s = "hi ${name
