//! tests: J05016 member-class-creation-capture
//! verdict: javac 27.0.1.1 reject h=5406dd31b174257c compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@6:5
class Outer {
    class A {}
    static class Holder { Outer this$0; }
    class Inner extends Holder {
//  ^^^^^ J05016 member-class-creation-capture
        class Deep { Object c = new A(); }
    }
    class Unused extends Holder {
        class Deep { Object make(Outer other) { return other.new A(); } }
    }
}
