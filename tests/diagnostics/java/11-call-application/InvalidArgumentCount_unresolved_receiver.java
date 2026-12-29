//! tests: J11001 unresolved-receiver
//! verdict: javac 27.0.1.1 reject h=3850401946b0440a compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@6:9
class Use {
    void g() {}
    void calls() {
        missing.g(1, 2); //~ J06004
    }
}
