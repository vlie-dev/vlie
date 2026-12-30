//! tests: J05016 enclosing-instance-read
//! verdict: javac 27.0.1.1 reject h=a932599f20c70215 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@10:12 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@16:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@20:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@24:5
import java.util.Objects;
class Outer {
    int field;
    void method() {}
    static class Holder {
        Outer this$0 = null;
    }
    public class ReadsInInitializer extends Holder {
//         ^^^^^ J05016 enclosing-instance-read
        {
            Objects.requireNonNull(Outer.this);
        }
    }
    class ReadsInMethod extends Holder {
//  ^^^^^ J05016 enclosing-instance-read
        int read() { return field; }
    }
    class ReadsInLambda extends Holder {
//  ^^^^^ J05016 enclosing-instance-read
        Runnable task() { return () -> method(); }
    }
    class ReadsInFieldInitializer extends Holder {
//  ^^^^^ J05016 enclosing-instance-read
        int copy = field;
    }
}
