//! verdict: javac 27.0.1.1 reject h=d518741e2cbaf2d1 compiler.err.already.defined(-,kindname.variable)@6:9
enum Size {
    SMALL;

    int x;
    int x;
//      ^ J05006 enum-fields-of-one-name
}
