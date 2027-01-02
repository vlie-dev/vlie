//! release: 14
//! tests: J08001 standalone-switch-mixed-yields
//! verdict: javac 27.0.1.1 reject h=b6e50ebe5be06801 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:30
class MixedSwitchYields {
    void check(int n) {
        var first = switch (n) {
            case 0 -> { yield null; }
            case 1 -> { yield 1; }
            default -> { yield 2L; }
        };
        var second = switch (n) {
            case 0 -> { yield 2L; }
            case 1 -> { yield 1; }
            default -> { yield null; }
        };
        Number a = first;
        Number b = second;
        first.longValue();
        second.longValue();
        long invalidFirst = first;
//~^ J08001 standalone-switch-mixed-yields
        long invalidSecond = second;
//~^ J08001 standalone-switch-mixed-yields
    }
}
