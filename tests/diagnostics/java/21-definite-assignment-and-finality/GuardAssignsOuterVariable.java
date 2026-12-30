//! verdict: javac 27.0.1.1 reject h=c4bf49e2b0047e4a compiler.err.cannot.assign.not.declared.guard@7:32 compiler.err.cannot.assign.not.declared.guard@14:33
class T {
    int f;
    void a(Object o) {
        boolean b;
        switch (o) {
            case Object x when b = true -> {}
//                             ^ J21008 guard-assigns-outer-local
            default -> {}
        }
    }
    void c(Object o) {
        switch (o) {
            case String s when (f = 2) > 1: break;
//                              ^ J21008 guard-assigns-field
            default: break;
        }
    }
}
