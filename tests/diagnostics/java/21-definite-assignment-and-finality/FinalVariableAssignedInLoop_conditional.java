//! verdict: javac 27.0.1.1 reject h=bc173f34914242b9 compiler.err.var.might.be.assigned.in.loop@5:53
class T {
    void f() {
        final int x;
        for (int n = 0; n < 3; n++) { if (n == 0) { x = 1; } }
//                                                  ^^^^^ J21003 assigned-under-condition-in-loop
    }
}
