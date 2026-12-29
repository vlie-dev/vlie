//! verdict: javac 27.0.1.1 reject h=13cbbe3396c34d4d compiler.err.type.found.req(compiler.misc.type.req.class.array,-)@12:25
class Refs {
    interface Sig {
        void m(int s);
    }

    Sig consume(Sig s) {
        return s;
    }

    void meth() {
        Sig s = consume(int::new);
//~^ J08011 primitive-constructor-reference
    }
}
