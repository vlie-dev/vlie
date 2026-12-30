//! verdict: javac 27.0.1.1 reject h=a0878f03aa35178a compiler.err.illegal.start.of.expr@5:20 compiler.err.illegal.start.of.expr@6:13 compiler.err.illegal.start.of.expr@7:9
// `void` starts a class literal and no other expression.
class Voids {
    void use(Object x) {
        Object a = void; //~ J01029 void-without-class
        use(void); //~ J01029 void-without-class
        void local = null; //~ J01029 void-without-class
    }
}
