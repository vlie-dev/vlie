//! verdict: kotlinc 2.4.20 reject h=2f357827f20b252e REDECLARATION@2:5 REDECLARATION@4:5
val item = 1
 // ^^^^ K05001 duplicate-top-level-property
val item = 2
 // ^^^^ K05001 duplicate-top-level-property
