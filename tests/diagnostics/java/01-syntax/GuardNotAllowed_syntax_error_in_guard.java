//! tests: J01082 syntax-error-in-guard
//! verdict: javac 25.0.5 reject h=86cceb7d7d5b4fe0 compiler.err.illegal.start.of.expr@8:29
// javac checks a guard's label once it has read the guard, so the syntax
// error the guard ends in hides the check.
class Guards {
    int f(int x) {
        return switch (x) {
            case 1 when x + -> 1;
//~^ J01029
            default -> 0;
        };
    }
}
