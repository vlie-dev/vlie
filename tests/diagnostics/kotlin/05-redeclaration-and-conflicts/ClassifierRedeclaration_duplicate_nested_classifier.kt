//! verdict: kotlinc 2.5.0 reject h=2c5d171e1e5ab546 REDECLARATION@3:11 REDECLARATION@4:11
class Outer {
    class Inner //~ K05002 duplicate-nested-classifier
    class Inner
       // ^^^^^ K05002 duplicate-nested-classifier
}
