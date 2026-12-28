//! verdict: kotlinc 2.4.20 reject h=884c4d73c61e6563 REDECLARATION@3:9 REDECLARATION@5:9
// Two extension properties on one receiver type collide.
val Int.unit: Long get() = 1L
     // ^^^^ K05001
val Int.unit: Long get() = 2L
     // ^^^^ K05001
