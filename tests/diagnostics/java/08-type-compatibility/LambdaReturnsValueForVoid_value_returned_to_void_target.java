//! verdict: javac 27.0.1.1 reject h=9e216e8da83b2ec8 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@6:37 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@8:39 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@10:28 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@12:55
import java.util.function.Supplier;

class L {
    void f() {
        Runnable r = () -> { return 1; };
//                                  ^ J08043 value-returned-to-void-target
        Supplier<Integer> s = () -> { return; };
//                                    ^^^^^^^ J08044 no-value-returned-to-value-target
        Runnable e = () -> 1;
//                         ^ J08019 non-statement-body-for-void-target
        Supplier<Integer> v = () -> System.out.println();
//                                  ^^^^^^^^^^^^^^^^^^^^ J08009 void-body-for-value-target
    }
}
