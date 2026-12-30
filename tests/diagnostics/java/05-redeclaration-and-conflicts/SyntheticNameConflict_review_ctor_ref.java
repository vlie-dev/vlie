//! tests: J05016 constructor-reference-capture
//! verdict: javac 27.0.1.1 reject h=c57c5f97e470a462 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@7:5
import java.util.function.Supplier;
class Outer {
    class A {}
    static class Holder { Outer this$0; }
    class Inner extends Holder {
//  ^^^^^ J05016 constructor-reference-capture
        class Deep { Supplier<Object> s = A::new; }
    }
}
