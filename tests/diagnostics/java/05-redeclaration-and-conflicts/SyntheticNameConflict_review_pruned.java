//! tests: J05016 pruned-branch-capture
//! verdict: javac 27.0.1.1 reject h=d968b73f3cbd99a9 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@11:5
class Outer {
    static class Holder { Outer this$0; }
    class Unused extends Holder {
        class Deep {
            void m() { if (false) { Object o = Outer.this; } }
            Object c = true ? null : Outer.this;
        }
    }
    class Retained extends Holder {
//  ^^^^^ J05016 pruned-branch-capture
        class Deep {
            void m() { if (false) { class Local { Object c = Outer.this; } } }
        }
    }
}
