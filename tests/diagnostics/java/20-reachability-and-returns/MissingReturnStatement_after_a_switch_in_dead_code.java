//! varies: a switch expression in dead code before the end
//! verdict: javac 27.0.1.1 reject h=b9d1287e4c08521a compiler.err.unreachable.stmt@9:13 compiler.err.missing.ret.stmt@11:5 compiler.err.unreachable.stmt@16:9 compiler.err.missing.ret.stmt@18:5 compiler.err.unreachable.stmt@23:13 compiler.err.switch.expression.empty@23:17 compiler.err.unreachable.stmt@30:13 compiler.err.switch.expression.no.result.expressions@30:17
// A value an arm gives starts a path of its own to the end of the switch
// expression, so javac takes the code after it as reached although the
// statement that holds it isn't. A switch without a value starts none.
class SwitchInDeadCode {
    int ruleValue(int v) {
        return 1;
        int r = switch (v) { default -> 1; };
//~^ J20001
    }
//~^ J20003

    int ruleValueAsAnArgument(int v) {
        return 1;
        take(switch (v) { default -> 1; });
//~^ J20001
    }
//~^ J20003

    int noCase(int v) {
        return 1;
        int r = switch (v) { };
//~^ J20001
//~^^ J22016
    }

    int everyArmThrows(int v) {
        return 1;
        int r = switch (v) { default -> throw new IllegalStateException(); };
//~^ J20001
//~^^ J20007
    }

    void take(int value) {
    }
}
