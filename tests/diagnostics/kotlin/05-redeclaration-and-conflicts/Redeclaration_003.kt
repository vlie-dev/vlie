//! verdict: kotlinc 2.4.20 reject h=0cc6cc5ceb135051 REDECLARATION@3:5 REDECLARATION@5:5
// Varies `var` for duplicate-top-level-property.
var a = 1
 // ^ K05001 duplicate-top-level-property
var a = 2
 // ^ K05001 duplicate-top-level-property
