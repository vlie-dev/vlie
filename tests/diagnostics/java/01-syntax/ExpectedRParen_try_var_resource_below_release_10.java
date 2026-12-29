//! tests: J01002 try-resource-declarators
//! release: 9
//! at: J01001@12:38 J01004@17:2
//! verdict: javac 27.0.1.1 reject h=70fc2824406cded8 compiler.warn.restricted.type.not.allowed@5:7 compiler.warn.restricted.type.not.allowed@12:18 compiler.err.expected@12:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@12:33 compiler.err.expected@12:38 compiler.err.premature.eof@17:2
class var implements AutoCloseable {
//~^ J27015 type-declared-with-restricted-name
    public void close() {}
}

class C {
    void m() {
        try (var a = new var(), b = a) { }
        //~^ J27015 restricted-name-as-a-type
        //~^^ J01002 try-resource-declarators
//~^^^ J06004
    }
}
