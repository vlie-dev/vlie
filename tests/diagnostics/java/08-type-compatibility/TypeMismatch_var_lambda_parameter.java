//! tests: J08001 var-lambda-parameter
//! verdict: javac 27.0.1.1 reject h=99a25668047011f1 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:53 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:76
// A lambda parameter declared `var` is implicitly typed (JLS 15.27.1): it
// takes its type from the target's function type, as a bare one does, so
// using it where its type doesn't fit is a mismatch, and using it where it
// fits is none.
import java.util.function.BiConsumer;
import java.util.function.Consumer;

class VarParams {
    void m() {
        Consumer<String> bad = (var s) -> { int n = s; };
//                                                  ^ J08001 var-lambda-parameter
        BiConsumer<String, Integer> pair = (var s, var i) -> { boolean b = i; };
//                                                                         ^ J08001 var-lambda-parameter
        Consumer<String> fine = (var s) -> { int n = s.length(); };
        BiConsumer<String, Integer> sum = (var s, var i) -> { int n = s.length() + i; };
    }
}
