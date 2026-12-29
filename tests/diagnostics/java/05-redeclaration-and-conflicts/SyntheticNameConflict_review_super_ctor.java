//! tests: J05016 superclass-constructor-capture
//! verdict: javac 27.0.1.1 reject h=096bbd44c48624f2 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@6:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@10:5
class Outer {
    class A {}
    static class Holder { Outer this$0; }
    class Implicit extends Holder {
//  ^^^^^ J05016 superclass-constructor-capture
        class Deep extends A {}
    }
    class Explicit extends Holder {
//  ^^^^^ J05016 superclass-constructor-capture
        class Deep extends A { Deep() { super(); } }
    }
    class Qualified extends Holder {
        class Deep extends A { Deep(Outer other) { other.super(); } }
    }
}
