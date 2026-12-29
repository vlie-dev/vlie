//! tests: K29005 unresolved-return-type
//! options: -Wextra
//! verdict: kotlinc 2.4.20 reject h=717cdc3a60f06887 UNRESOLVED_REFERENCE@4:24
interface A { fun f(): Missing } //~ K06001
