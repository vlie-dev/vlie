//! tests: J01082 syntax-error-in-guard
//! verdict: javac 27.0.1.1 reject h=507dd685bee6cc8d compiler.err.illegal.start.of.expr@8:29
// javac checks a guard's label once it has read the guard, so the syntax
// error the guard ends in hides the check.
class Guards {
    int f(int x) {
        return switch (x) {
            case 1 when x + -> 1;
//~^ J01008
            default -> 0;
        };
    }
}
