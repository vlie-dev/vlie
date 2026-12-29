//! verdict: kotlinc 2.4.20 reject h=cf01c784e6faea05 CLASSIFIER_REDECLARATION@4:11 CLASSIFIER_REDECLARATION@6:11
// Backticks don't change a classifier's name.
class Outer {
    class Item
//        ^^^^ K05002 quoted-nested-classifier
    class `Item`
//        ^^^^^^ K05002 quoted-nested-classifier
}
