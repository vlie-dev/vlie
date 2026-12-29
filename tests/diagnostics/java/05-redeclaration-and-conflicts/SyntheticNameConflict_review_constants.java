//! tests: J05016 constant-variable-capture
//! verdict: javac 27.0.1.1 reject h=bce0adca43941869 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@8:5
class Outer {
    final int K = 1;
    static class Holder { Outer this$0; }
    class Direct extends Holder { int c = K; }
    class Nested extends Holder { class Deep { int c = K; } }
    class Qualified extends Holder {
//  ^^^^^ J05016 constant-variable-capture
        class Deep { int c = Outer.this.K; }
    }
}
