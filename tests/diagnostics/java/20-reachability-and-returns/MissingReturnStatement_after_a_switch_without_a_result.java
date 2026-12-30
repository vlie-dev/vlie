//! varies: a switch expression with no case or no value before the end
//! verdict: javac 27.0.1.1 reject h=5bb42f75d707ddb2 compiler.err.switch.expression.empty@9:17 compiler.err.switch.expression.empty@13:17 compiler.err.missing.ret.stmt@15:5 compiler.err.switch.expression.no.result.expressions@19:17 compiler.err.missing.ret.stmt@21:5 compiler.err.switch.expression.no.result.expressions@25:17 compiler.err.missing.ret.stmt@27:5 compiler.err.switch.expression.empty@31:14 compiler.err.missing.ret.stmt@33:5 compiler.err.switch.expression.empty@37:51 compiler.err.missing.ret.stmt@39:5 compiler.err.switch.expression.no.result.expressions@43:17 compiler.err.switch.expression.empty@43:51 compiler.err.rule.completes.normally@43:67 compiler.err.switch.expression.empty@51:23 compiler.err.missing.ret.stmt@53:5 compiler.err.switch.expression.empty@57:16 compiler.err.switch.expression.empty@63:17 compiler.err.switch.expression.no.result.expressions@70:17 compiler.err.var.might.not.have.been.initialized@79:16 compiler.err.switch.expression.empty@84:17 compiler.err.unreachable.stmt@87:9 compiler.err.switch.expression.empty@92:49 compiler.err.switch.expression.empty@94:35 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.lambda,-)@96:31 compiler.err.switch.expression.empty@96:47
// A switch expression ends no path, whatever its arms do: javac takes the
// code after one that has no case, or whose every arm throws or never ends,
// as reachable, and every local as definitely assigned there.
import java.util.function.IntSupplier;

class SwitchWithoutAResult {
    int field = switch (1) { };
//~^ J22016

    int local(int v) {
        int r = switch (v) { };
//~^ J22016
    }
//~^ J20003

    int everyArmThrows(int v) {
        int r = switch (v) { default -> throw new IllegalStateException(); };
//~^ J20007
    }
//~^ J20003

    int armNeverEnds(int v) {
        int r = switch (v) { default -> { while (true) { } } };
//~^ J20007
    }
//~^ J20003

    int argument(int v) {
        take(switch (v) { });
//~^ J22016
    }
//~^ J20003

    int nested(int v) {
        int r = switch (v) { default -> { int q = switch (v) { }; yield q; } };
//~^ J22016
    }
//~^ J20003

    int nestedWithoutAYield(int v) {
        int r = switch (v) { default -> { int q = switch (v) { }; } };
//~^ J20007
//~^^ J20006
//~^^^ J22016
        return r;
    }

    int inTry(int v) {
        try { int r = switch (v) { }; } finally { v++; }
//~^ J22016
    }
//~^ J20003

    int returned(int v) {
        return switch (v) { };
//~^ J22016
    }

    int readAfterIt(int v) {
        int x;
        int r = switch (v) { };
//~^ J22016
        return x;
    }

    int assignedAfterIt(int v) {
        final int x;
        int r = switch (v) { default -> throw new IllegalStateException(); };
//~^ J20007
        x = 1;
        return x;
    }

    int readAfterAnArmWithAValue(int v) {
        int x;
        int r = switch (v) { case 1 -> throw new IllegalStateException(); default -> 1; };
        return x;
//~^ J21001
    }

    void deadCodeAfterIt(int v) {
        int r = switch (v) { };
//~^ J22016
        return;
        take(r);
//~^ J20001
    }

    void lambdas(int v) {
        Runnable block = () -> { int x; int r = switch (v) { }; x++; };
//~^ J22016
        IntSupplier value = () -> switch (v) { };
//~^ J22016
        IntSupplier missing = () -> { int r = switch (v) { }; };
//~^ J08044
//~^^ J22016
    }

    void take(int value) {
    }
}
