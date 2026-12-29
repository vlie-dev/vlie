//! tests: J05016 erased-superclass-field-capture
//! verdict: javac 27.0.1.1 reject h=e470c6a3dc83cffd compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@6:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@12:9
class Outer {
    int f;
    static class Holder<T extends Outer> { T this$0; }
    class Inner extends Holder<Outer> {
//  ^^^^^ J05016 erased-superclass-field-capture
        class Deep { Object c = Outer.this; }
    }
    void run() {
        class B<T extends Outer> { T this$0; }
        class L extends B<Outer> {
//      ^^^^^ J05016 erased-superclass-field-capture
            class Deep { int c = f; }
        }
    }
}
