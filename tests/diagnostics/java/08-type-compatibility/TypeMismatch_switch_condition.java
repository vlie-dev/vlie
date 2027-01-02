//! release: 14
//! tests: J08001 standalone-switch-condition
//! verdict: javac 27.0.1.1 reject h=d2a05f8519dcff1e compiler.err.prob.found.req(compiler.misc.incompatible.type.in.switch.expression,-)@6:37 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.switch.expression,-)@8:45 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.switch.expression,-)@10:48
class SwitchConditions {
    void check(int n) {
        if (switch (n) { default -> 1; }) {}
//~^ J08001 standalone-switch-condition
        if (switch (n) { default -> { yield 1; } }) {}
//~^ J08001 standalone-switch-condition
        while (switch (n) { default -> { yield 1; } }) { break; }
//~^ J08001 standalone-switch-condition
        if (switch (n) { default -> true; }) {}
        if (switch (n) { default -> { yield true; } }) {}
        while (switch (n) { default -> { yield n != 0; } }) { break; }
    }
}
