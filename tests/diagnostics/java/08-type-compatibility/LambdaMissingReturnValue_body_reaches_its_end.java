//! verdict: javac 27.0.1.1 reject h=ccecda3f89d9bff8 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@14:45 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:47 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@18:42 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@20:46 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@22:49 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@24:49 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@24:64 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@27:37 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@29:48 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@31:42 compiler.err.unreachable.stmt@31:60 compiler.err.unreachable.stmt@37:65
// A block body for a value result gives no value when control reaches its
// end, whatever it returns on other paths. javac reads on past a statement it
// reports as unreachable, so an end after one counts as reached.
import java.util.function.IntSupplier;
import java.util.function.IntUnaryOperator;

class LambdaBodyReachesItsEnd {
    enum Color { RED }

    static void run() {}
    static void take(IntSupplier supplier) {}

    IntSupplier onePath(boolean c) { return () -> { if (c) return 1; }; }
//                                          ^ J08044 body-reaches-its-end
    IntUnaryOperator withParameter() { return x -> { if (x > 1) return 1; }; }
//                                            ^ J08044
    IntSupplier loop(boolean c) { return () -> { while (c) { return 1; } }; }
//                                       ^ J08044
    IntSupplier noReturn(boolean c) { return () -> { while (c) { run(); } }; }
//                                           ^ J08044
    IntSupplier oldSwitch(Color color) { return () -> { switch (color) { case RED: return 1; } }; }
//                                              ^ J08044
    IntSupplier emptyReturn(boolean c) { return () -> { if (c) return; }; }
//                                              ^ J08044
//                                                             ^ J08044
    void argument(boolean c) { take(() -> { if (c) return 1; }); }
//                                  ^ J08044
    void emptyReturnArgument(boolean c) { take(() -> { if (c) return; }); }
//                                             ^ J08044
    IntSupplier afterDeadCode() { return () -> { return 1; run(); }; }
//                                       ^ J08044
//                                                         ^ J20001

    IntSupplier bothBranches(boolean c) { return () -> { if (c) return 1; else return 2; }; }
    IntSupplier forever() { return () -> { while (true) { run(); } }; }
    IntSupplier deadEmptyStatement() { return () -> { return 1; ; }; }
//                                                              ^ J20001
    IntSupplier throwing() { return () -> { throw new IllegalStateException(); }; }
    IntSupplier patternSwitch(Object o) {
        return () -> { switch (o) { case String s: return 1; case Object p: return 2; } };
    }
}
