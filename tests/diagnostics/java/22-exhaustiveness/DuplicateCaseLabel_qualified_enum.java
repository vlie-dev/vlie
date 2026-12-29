//! verdict: javac 27.0.1.1 reject h=8890b6e8e115b2e4 compiler.err.duplicate.case.label@7:18
class T {
    enum Color { RED, GREEN }
    int f(Color c) {
        return switch (c) {
            case RED -> 1;
            case Color.RED -> 2;
//          ^^^^^^^^^^^^^^ J22004 qualified-and-simple-enum-label
            default -> 0;
        };
    }
}
