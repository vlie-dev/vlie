//! verdict: javac 27.0.1.1 reject h=ca7be863a2498f65 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@5:34
import java.util.function.Function;

class BoundMethodReferenceToStaticBinary {
    Function<Object, String> f = ""::valueOf;
//                               ^ J08046 binary-static-method
}
