//! verdict: javac 27.0.1.1 reject h=b6991dfd7492652f compiler.err.duplicate.case.label@9:13 compiler.err.duplicate.case.label@21:13 compiler.err.duplicate.case.label@32:13
class D {
    static final int K = 1;

    int f(int x) {
        switch (x) {
            case K:
                return 1;
            case 1:
//          ^^^^^^ J22004 equal-constant-values
                return 2;
            default:
                return 0;
        }
    }

    int g(char c) {
        switch (c) {
            case 'a':
                return 1;
            case 97:
//          ^^^^^^^ J22004 equal-constant-values
                return 2;
            default:
                return 0;
        }
    }

    int h(String s) {
        return switch (s) {
            case "x" -> 1;
            case "y", "x" -> 2;
//          ^^^^^^^^^^^^^ J22004 equal-constant-values
            default -> 0;
        };
    }
}
