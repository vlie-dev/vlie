//! verdict: javac 27.0.1.1 reject h=47da8504e2fd9240 compiler.err.unreachable.stmt@7:13 compiler.err.unreachable.stmt@13:13
class U {
    static final boolean RUNNING = true;

    void f() {
        while (RUNNING) {}
        int a = 1;
//          ^ J20001 statement-after-constant-loop
    }

    void g() {
        while (1 < 2) {}
        int b = 1;
//          ^ J20001 statement-after-constant-loop
    }
}
