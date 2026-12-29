//! verdict: javac 27.0.1.1 reject h=9ef2587ba7d14c0e compiler.err.default.label.not.allowed@5:18 compiler.err.default.label.not.allowed@11:18
class T {
    void a(Object o) {
        switch (o) {
            case default: break;
//               ^^^^^^^ J01081 bare-case-default
        }
    }
    void b(Object o) {
        switch (o) {
            case default -> {}
//               ^^^^^^^ J01081 bare-case-default
        }
    }
}
