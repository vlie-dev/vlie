//! release: 21
//! verdict: javac 27.0.1.1 reject h=c6a7a28ab5a51f1e compiler.err.feature.not.supported.in.source(compiler.misc.feature.flexible.constructors,-)@10:14
class Base {
    Base(int n) {}
}

class Prologue extends Base {
    Prologue(int n) {
        int m = n + 1;
        super(m);
//      ^^^^^ J27014 statement-before-super-below-release-25
    }
}
