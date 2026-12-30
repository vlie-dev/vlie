//! verdict: kotlinc 2.4.20 reject h=33c651f83d36de7b REDECLARATION@3:5 REDECLARATION@5:5
// Two mutable top-level properties also collide.
var a = 1
 // ^ K05001 duplicate-top-level-mutable-property
var a = 2
 // ^ K05001 duplicate-top-level-mutable-property
