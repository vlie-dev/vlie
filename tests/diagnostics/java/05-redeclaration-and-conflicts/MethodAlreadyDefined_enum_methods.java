//! verdict: javac 25.0.5 reject h=1f60bc05ee9dede5 compiler.err.already.defined(-,kindname.method)@7:10
enum Mode {
    ON;

    void m() {}

    void m() {}
//       ^ J05007 enum-methods-of-one-signature
}
