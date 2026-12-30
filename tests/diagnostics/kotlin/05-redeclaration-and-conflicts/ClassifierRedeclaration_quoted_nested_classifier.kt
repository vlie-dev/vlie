//! verdict: kotlinc 2.5.0 reject h=cf01c784e6faea05 REDECLARATION@4:11 REDECLARATION@6:11
// Backticks don't change a classifier's name.
class Outer {
    class Item
//        ^^^^ K05002 quoted-nested-classifier
    class `Item`
//        ^^^^^^ K05002 quoted-nested-classifier
}
