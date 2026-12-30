//! verdict: javac 27.0.1.1 reject h=df866312a32a0db8 compiler.err.default.label.not.allowed@5:21
class Labels {
    int f(int x) {
        return switch (x) {
            case 1, default -> 0;
//~^ J01081 default-among-constant-labels
        };
    }
}
