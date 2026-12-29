//! verdict: javac 27.0.1.1 reject h=f277132954130003 compiler.err.guard.not.allowed@5:20
class Guards {
    int f(int x) {
        return switch (x) {
            case 1 when x > 0 -> 1;
//~^ J01082 guard-after-a-constant
            default -> 0;
        };
    }
}
