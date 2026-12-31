//! xlint: unchecked
//! verdict: javac 27.0.1.1 reject h=afe4f825f403c3e7 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.implement,-)@13:17 compiler.warn.override.unchecked.thrown(compiler.misc.cant.implement,-)@13:17
interface Generic {
    <E extends Exception> void run() throws E;
}

interface Strict {
    void run();
}

class Derived implements Generic, Strict {
    @Override
    public void run() throws java.io.IOException {}
//  ^^^^^^^^^^^^^^^ J13006 interface-method
//              ^^^ J13015 non-generic-override-of-generic-method
}
