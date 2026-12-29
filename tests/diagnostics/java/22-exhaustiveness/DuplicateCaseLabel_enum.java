//! verdict: javac 27.0.1.1 reject h=5a83e08db14bef3d compiler.err.duplicate.case.label@8:25
class D {
    enum Color { RED, GREEN, BLUE }

    int f(Color c) {
        return switch (c) {
            case RED -> 1;
            case GREEN, RED -> 2;
//          ^^^^^^^^^^^^^^^ J22004 repeated-enum-constant
            default -> 0;
        };
    }
}
