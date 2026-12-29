//! verdict: kotlinc 2.4.20 reject h=2a2660b4395420e2 ILLEGAL_ESCAPE@3:9 ILLEGAL_ESCAPE@4:9 ILLEGAL_ESCAPE@5:9
//! tests: K00027 short-character-unicode-escape
val a = '\u0' //~ K00027
val b = '\u00' //~ K00027
val c = '\u000' //~ K00027
