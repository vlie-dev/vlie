//! verdict: javac 27.0.1.1 reject h=b8a02b2807031979 compiler.err.illegal.default.super.call(compiler.misc.overridden.default,-)@14:24
interface Base {
    default void run() { }
}

interface Faster extends Base {
    default void run() { }
}

interface Plain extends Base { }

class Runner implements Faster, Plain {
    void go() {
        Plain.super.run();
//~^ J07019 method-overridden-by-another-direct-supertype
    }
}
