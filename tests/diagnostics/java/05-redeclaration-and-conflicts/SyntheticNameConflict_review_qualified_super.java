//! tests: J05016 qualified-super-capture
//! verdict: javac 27.0.1.1 reject h=a05e5b2b3af0e3a1 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@5:5
class Outer {
    static class Holder { Outer this$0; }
    class Inner extends Holder {
//  ^^^^^ J05016 qualified-super-capture
        class Deep { int c = Outer.super.hashCode(); }
    }
}
