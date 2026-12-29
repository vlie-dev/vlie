//! verdict: kotlinc 2.4.20 reject h=2c5d171e1e5ab546 CLASSIFIER_REDECLARATION@3:11 CLASSIFIER_REDECLARATION@4:11
class Outer {
    class Inner //~ K05002 duplicate-nested-classifier
    class Inner
       // ^^^^^ K05002 duplicate-nested-classifier
}
