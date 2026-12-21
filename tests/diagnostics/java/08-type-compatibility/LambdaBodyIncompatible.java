//! verdict: javac 25.0.5 reject h=441d1081d805b314 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@6:37 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@8:39 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@10:28 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@12:55
import java.util.function.Supplier;

class L {
    void f() {
        Runnable r = () -> { return 1; };
//                                  ^ J08009 value-returned-to-void-target
        Supplier<Integer> s = () -> { return; };
//                                    ^^^^^^^ J08009 no-value-returned-to-value-target
        Runnable e = () -> 1;
//                         ^ J08019 non-statement-body-for-void-target
        Supplier<Integer> v = () -> System.out.println();
//                                  ^^^^^^^^^^^^^^^^^^^^ J08009 void-body-for-value-target
    }
}
