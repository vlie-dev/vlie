//! tests: J05016 non-inherited-private-member-capture
//! verdict: javac 27.0.1.1 reject h=2c516c6e3af6eeb5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@6:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@10:5
class Outer {
    private int f;
    Outer this$0;
    class Direct extends Outer {
//  ^^^^^ J05016 non-inherited-private-member-capture
        int c = f;
    }
    class Inner extends Outer {
//  ^^^^^ J05016 non-inherited-private-member-capture
        class Deep { int c = f; }
    }
}
