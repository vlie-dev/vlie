//! verdict: javac 27.0.1.1 reject h=13e0d86acc92f847 compiler.err.type.found.req(compiler.misc.type.req.ref,-)@4:9
class ReferenceTypeRequiredBinary {
    void f() {
        synchronized ("".length()) {}
//                    ^ J08011 binary-primitive-lock
    }
}
