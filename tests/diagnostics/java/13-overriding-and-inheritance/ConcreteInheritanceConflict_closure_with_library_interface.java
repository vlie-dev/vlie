//! tests: J13010 closure-with-library-interface
//! verdict: javac 27.0.1.1 reject h=ac39c8320eb211ea compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@11:1
interface Named extends Runnable {
    default void describe() {}
}

interface Labeled {
    default void describe() {}
}

class Both implements Named, Labeled {
//~^ J13010 closure-with-library-interface
    public void run() {}
}
