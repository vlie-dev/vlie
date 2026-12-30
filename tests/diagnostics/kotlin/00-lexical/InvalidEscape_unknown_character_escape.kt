//! verdict: kotlinc 2.5.0 reject h=c35d3ffbdbb3a60d ILLEGAL_ESCAPE@3:9
//! tests: K00006 unknown-character-escape
val c = '\q' //~ K00006
