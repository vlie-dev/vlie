//! verdict: javac 27.0.1.1 reject h=6028bb241bd01384 compiler.err.illegal.start.of.expr@5:30
class Foo {
    int bad(int x) {
        return switch (x) {
            case 1 -> { yield; }
                          // ^ J01064 yield-without-value
            default -> 0;
        };
    }
}
