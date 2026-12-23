//! verdict: kotlinc 2.4.20 reject h=dbcec3535092e92a REDECLARATION@3:9 REDECLARATION@4:9
// Two extension properties on one receiver type collide.
val Int.unit: Long get() = 1L
val Int.unit: Long get() = 2L
     // ^^^^ K05001
