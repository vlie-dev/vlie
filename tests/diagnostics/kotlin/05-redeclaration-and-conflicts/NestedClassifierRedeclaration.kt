//! verdict: kotlinc 2.4.20 reject h=30ae3f26734c6a09 CLASSIFIER_REDECLARATION@3:11 CLASSIFIER_REDECLARATION@4:11
class Outer {
    class Inner
    class Inner
       // ^^^^^ K05002 duplicate-nested-classifier
}
