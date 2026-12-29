//! tests: J22001 all-constants-of-sealed-enum
//! expect: none
//! verdict: javac 27.0.1.1 accept h=08793935213ca7f8
class Shapes {
    enum Shape { SQUARE { int sides() { return 4; } }, CIRCLE; int sides() { return 0; } }

    static String name(Shape s) {
        return switch (s) {
            case SQUARE -> "square";
            case CIRCLE -> "circle";
        };
    }
}
