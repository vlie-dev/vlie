//! verdict: javac 25.0.5 reject h=cf4dfcd001253f41 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@10:16 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@10:21
// A deferred Java lambda unified with a functional interface walks its body
// against the SAM return type in Phase 2, reporting both the parameter count
// mismatch and the incompatible return value, as javac does.
import java.util.Comparator;

class DeferredLambdaSamBodyIncompatible {
    Comparator<String> wrongArityAndBody(boolean c, Comparator<String> cmp) {
        if (c) return cmp;
        return p -> "x";
//             ^^^^^^^^ J08026 parameter-count
//                  ^^^ J08009 value-not-converted
    }
}
