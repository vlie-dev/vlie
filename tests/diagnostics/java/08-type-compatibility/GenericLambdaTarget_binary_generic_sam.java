//! verdict: javac 27.0.1.1 reject h=cf0374ba7f78c7df compiler.err.prob.found.req(compiler.misc.invalid.generic.lambda.target,-)@12:13
// ===== file: classpath/api/p/Gen.java =====
package p;

public interface Gen {
    <T> T apply(T x);
}
// ===== file: Use.java =====
import p.Gen;

class Use {
    Gen g = x -> x;
//          ^ J08024 binary-generic-sam
}
