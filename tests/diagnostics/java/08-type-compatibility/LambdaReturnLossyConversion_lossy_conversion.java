//! tests: J08042 lossy-conversion
//! verdict: javac 27.0.1.1 reject h=84744a1d8a2d0dc3 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@7:34 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@10:16
import java.util.function.IntSupplier;

class Lambdas {
    long wide = 1L;
    IntSupplier narrowed = () -> wide;
    //~^ J08042 lossy-conversion
    IntSupplier block = () -> {
        return wide;
    //~^ J08042 lossy-conversion
    };
}
