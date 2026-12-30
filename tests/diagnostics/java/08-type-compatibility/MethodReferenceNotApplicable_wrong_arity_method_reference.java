//! verdict: javac 27.0.1.1 reject h=e4ad4c29e6e5ebd4 compiler.err.prob.found.req(compiler.misc.invalid.mref,-)@8:51
import java.util.function.BiFunction;

class M {
    static int one(int a) { return a; }

    void f() {
        BiFunction<Integer, Integer, Integer> g = M::one;
//                                                ^^^^^^ J08010 wrong-arity-method-reference
    }
}
