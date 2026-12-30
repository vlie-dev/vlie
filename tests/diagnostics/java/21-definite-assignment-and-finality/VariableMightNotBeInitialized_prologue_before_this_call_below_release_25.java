//! release: 21
//! tests: J21001 field-assigned-by-this-call-after-prologue-below-release-25
//! verdict: javac 27.0.1.1 reject h=71336f810caa2ef2 compiler.err.feature.not.supported.in.source(compiler.misc.feature.flexible.constructors,-)@9:13
class D {
    final int x;

    public D(int a) {
        if (a < 0) throw new IllegalArgumentException();
        this();
//      ^^^^ J27014 statement-before-this-below-release-25
    }

    public D() {
        x = 1;
    }
}
