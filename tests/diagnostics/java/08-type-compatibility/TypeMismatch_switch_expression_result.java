//! tests: J08001 switch-expression-result
//! verdict: javac 27.0.1.1 reject h=6896fd012e49af74 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.switch.expression,-)@10:23 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.switch.expression,-)@17:23
class Switches {
    interface A { }

    interface B { }

    B pick(int n, A a, B b) {
        B arrow = switch (n) {
            case 0 -> a;
//~^ J08001 switch-expression-result
            default -> b;
        };
        return switch (n) {
            case 0 -> b;
            default -> {
                yield a;
//~^ J08001 switch-expression-result
            }
        };
    }
}
