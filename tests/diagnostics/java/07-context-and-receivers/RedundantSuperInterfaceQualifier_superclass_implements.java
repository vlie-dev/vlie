//! tests: J07006 qualifier-implemented-by-the-superclass
//! verdict: javac 27.0.1.1 reject h=9c853051f7b45034 compiler.err.illegal.default.super.call(compiler.misc.redundant.supertype,-)@11:12
interface Top {
    default void run() {}
}

abstract class Base implements Top {}

class Both extends Base implements Top {
    public void run() {
        Top.super.run();
//      ^ J07006 qualifier-implemented-by-the-superclass
    }
}
