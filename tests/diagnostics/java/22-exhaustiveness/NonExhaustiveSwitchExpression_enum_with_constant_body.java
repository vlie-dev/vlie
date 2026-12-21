//! verdict: javac 25.0.5 reject h=f0e1f0046a861217 compiler.err.not.exhaustive@6:16
class Shapes {
    enum Shape { SQUARE { int sides() { return 4; } }, CIRCLE; int sides() { return 0; } }

    static String name(Shape s) {
        return switch (s) { //~ J22001 sealed-enum-constant-missing
            case SQUARE -> "square";
        };
    }
}
