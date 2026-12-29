//! verdict: javac 27.0.1.1 reject h=821a5cd75bf11498 compiler.err.already.defined(-,kindname.variable)@3:17 compiler.err.already.defined(-,kindname.variable)@5:9
enum Color {
    RED, GREEN, RED;
//              ^ J05006 enum-constant-and-field-share-a-name
    int GREEN;
//      ^ J05006 enum-constant-and-field-share-a-name
}
