//! tests: J05016 enclosing-instance-read
//! verdict: javac 27.0.1.1 reject h=6f9efc663ca40218 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@7:5
class Outer {
    static class Holder {
        Outer this$0;
    }
    class Inner extends Holder {
//  ^^^^^ J05016 enclosing-instance-read
        class Deep {
            Object captured = Outer.this;
        }
    }
    class Unused extends Holder {
        class Deep {
            Object value = null;
        }
    }
}
