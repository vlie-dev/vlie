//! tests: J05016 local-and-anonymous-class
//! verdict: javac 27.0.1.1 reject h=cb58d2e1bf648f6c compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@9:9 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@13:41
class Outer {
    int field;
    static class Holder {
        Outer this$0 = null;
    }
    void method() {
        class Local extends Holder {
//      ^^^^^ J05016 local-and-anonymous-class
            int read() { return field; }
        }
        Object anonymous = new Holder() {
//                                      ^ J05016 local-and-anonymous-class
            int read() { return field; }
        };
    }
    static void inStatic() {
        class Local extends Holder {
            int own() { return 1; }
        }
    }
}
