//! tests: J05016 hidden-member-capture
//! verdict: javac 27.0.1.1 reject h=78e32ab96f8b423b compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@7:5
class Outer {
    int f;
    Outer this$0;
    static class Base extends Outer { private int f; }
    class Inner extends Base {
//  ^^^^^ J05016 hidden-member-capture
        class Deep { int c = f; }
    }
}
