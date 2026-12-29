//! verdict: javac 27.0.1.1 reject h=23f7f8c07cd75e50 compiler.err.prob.found.req(compiler.misc.invalid.generic.lambda.target,-)@5:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:21
class GenericLambdaTargetRecovery {
    interface Gen { <T> T apply(T x); }
    void f() {
        Gen g = x -> x;
//              ^ J08024 recovery-continues-analysis
        int after = "bad";
//                  ^ J08001
    }
}
