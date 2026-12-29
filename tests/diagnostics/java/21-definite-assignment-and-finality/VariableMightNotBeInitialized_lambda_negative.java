//! tests: J21001 lambda-states
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4f53250f9df567a9
class N {
    void use(int i) {}

    void lambdaLocalAssigned() { Runnable r = () -> { int y; y = 1; use(y); }; }
    void assignedBefore() { int x; x = 1; Runnable r = () -> use(x); }
    void parameterReassigned() { java.util.function.IntConsumer c = a -> { a = 2; use(a); }; }
    void lambdaLocalFinal() { Runnable r = () -> { final int f; f = 1; use(f); }; }
    void anonymousFieldShadows() {
        int f = 0;
        f = 1;
        Object o = new Object() { int f = 2; int g() { return f; } };
    }
}
