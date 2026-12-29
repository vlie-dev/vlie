//! tests: J01105 unresolved-case-name
//! verdict: javac 27.0.1.1 reject h=a4faa9bba8361f14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@6:18
class Labels {
    void run(Object o) {
        switch (o) {
            case Missing: break; //~ J06004
            default: break;
        }
    }
}
