//! tests: J08043 value-returned-to-void-target
//! verdict: javac 27.0.1.1 reject h=966ea280bfed280d compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@11:20 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@12:35 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@13:21 compiler.err.lambda.body.neither.value.nor.void.compatible@13:35 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@16:36 compiler.err.lambda.body.neither.value.nor.void.compatible@16:50 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@19:24 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@20:28 compiler.err.lambda.body.neither.value.nor.void.compatible@20:33 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.conditional,-)@23:21
import java.util.function.Consumer;
import java.util.function.Function;
class PolyCallbackCongruence {
    static void run(Consumer<String> f) {}
    static void read(Function<String,String> f) {}
    static <T> void generic(Consumer<String> f, T t) {}
    static <T> void genericRead(Function<String,String> f, T t) {}
    void check(boolean flag, int n) {
        run(flag ? x -> { if(flag) return; return x; } : x -> {}); //~ J08043 value-returned-to-void-target
        run(switch(n) { case 0 -> x -> { if(flag) return; return x; }; default -> x -> {}; }); //~ J08043 value-returned-to-void-target
        read(flag ? (String x) -> { if(flag) return; return x; } : x -> x);
        //~^ J10007 poly-value-target
        //~^^ J08044 block-without-return-for-value-target
        read(switch(n) { case 0 -> (String x) -> { if(flag) return; return x; }; default -> x -> x; });
        //~^ J10007 poly-value-target
        //~^^ J08044 block-without-return-for-value-target
        generic(flag ? x -> { if(flag) return; return x; } : x -> {}, 1); //~ J08043 value-returned-to-void-target
        genericRead(flag ? x -> { if(flag) return; return x; } : x -> x, 1);
        //~^ J10007 poly-value-target
        //~^^ J08044 block-without-return-for-value-target
        read(flag ? (String x) -> { if(flag) return; return x; } : (String x) -> x); //~ J11003 pertinent-poly-callback-result
    }
}
