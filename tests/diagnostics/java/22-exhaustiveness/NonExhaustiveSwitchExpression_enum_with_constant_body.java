//! verdict: javac 27.0.1.1 reject h=f0e1f0046a861217 compiler.err.not.exhaustive.details@6:16
class Shapes {
    enum Shape { SQUARE { int sides() { return 4; } }, CIRCLE; int sides() { return 0; } }

    static String name(Shape s) {
        return switch (s) { //~ J22001 sealed-enum-constant-missing
            case SQUARE -> "square";
        };
    }
}
