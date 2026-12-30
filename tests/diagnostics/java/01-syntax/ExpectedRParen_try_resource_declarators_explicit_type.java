//! tests: J01002 try-resource-declarators
//! at: J01001@8:34 J01004@12:2
//! verdict: javac 27.0.1.1 reject h=4e7ab5c12f14619a compiler.err.expected@8:27 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:29 compiler.err.expected@8:34 compiler.err.premature.eof@12:2
class C implements AutoCloseable {
    public void close() {}

    void m() {
        try (C a = new C(), b = a) { }
        //~^ J01002 try-resource-declarators
//~^^ J06004
    }
}
