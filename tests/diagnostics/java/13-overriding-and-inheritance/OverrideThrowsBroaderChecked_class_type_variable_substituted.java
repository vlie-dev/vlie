//! tests: J13006 class-type-variable-substituted
//! verdict: javac 27.0.1.1 reject h=dc6bfb68ad97c95a compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@11:10
import java.io.IOException;

class Generic<E extends Exception> {
    void run() throws E {}
}

class Narrowed extends Generic<IOException> {
    @Override
    void run() throws Exception {}
//  ^^^^^^^^ J13006 class-type-variable-substituted
}
