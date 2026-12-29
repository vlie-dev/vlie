//! tests: J05016 anonymous-class-creation-capture
//! verdict: javac 27.0.1.1 reject h=505c7910aabee364 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@6:5
class Outer {
    class A {}
    static class Holder { Outer this$0; }
    class Inner extends Holder {
//  ^^^^^ J05016 anonymous-class-creation-capture
        Object make() { return new A() {}; }
    }
    class Unused extends Holder {
        Object make(Outer other) { return other.new A() {}; }
    }
}
