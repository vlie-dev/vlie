//! tests: J05016 local-class-creation-capture
//! verdict: javac 27.0.1.1 reject h=61a94891a9231061 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@7:9
class Outer {
    static class Holder { Outer this$0; }
    void run() {
        class L {}
        class Inner extends Holder {
//      ^^^^^ J05016 local-class-creation-capture
            class Deep { Object c = new L(); }
        }
    }
}
