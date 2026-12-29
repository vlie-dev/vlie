//! tests: J05016 serializable-inner-class
//! verdict: javac 27.0.1.1 reject h=22c64fa6e726d4ae compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@8:5
import java.io.Serializable;
class Outer {
    static class Holder {
        Outer this$0 = null;
    }
    class Kept extends Holder implements Serializable {
//  ^^^^^ J05016 serializable-inner-class
    }
}
