//! verdict: kotlinc 2.4.20 reject h=1d9e732b095a83b4 ILLEGAL_ESCAPE@3:9
//! tests: K00007 empty-character-unicode-escape
val c = '\u' //~ K00007
