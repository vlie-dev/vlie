//! verdict: kotlinc 2.4.20 reject h=682be78cec68b85f REDECLARATION@3:9 REDECLARATION@5:9
// Two extension properties on one receiver type collide.
val Int.unit: Long get() = 1L
     // ^^^^ K05001 same-receiver-property
val Int.unit: Long get() = 2L
     // ^^^^ K05001 same-receiver-property
