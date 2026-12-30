//! verdict: javac 27.0.1.1 reject h=3adc8b58ce77e1e6 compiler.err.illegal.default.super.call(compiler.misc.redundant.supertype,-)@12:12
interface Top {
    default void run() {}
}

interface Middle extends Top {
    default void run() {}
}

class Both implements Top, Middle {
    public void run() {
        Top.super.run();
//      ^ J07006 qualifier-extended-by-another-direct-supertype
    }
}
