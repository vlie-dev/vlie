//! tests: J05016 field-kept-below-release-18
//! release: 17
//! verdict: javac 27.0.1.1 reject h=f828bc5e60ddaa41 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@9:5 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@13:5
class Outer {
    void method() {}
    static class Holder {
        Outer this$0 = null;
    }
    class Unused extends Holder {
//  ^^^^^ J05016 field-kept-below-release-18
        int own() { return 1; }
    }
    class ReadsInConstructor extends Holder {
//  ^^^^^ J05016 field-kept-below-release-18
        ReadsInConstructor() { method(); }
    }
}
