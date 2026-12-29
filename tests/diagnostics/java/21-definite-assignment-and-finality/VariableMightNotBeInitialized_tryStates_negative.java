//! tests: J21001 try-handler-states
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e2a857fdf8c28147
class T {
    void assignedOnBothPaths() {
        int x;
        try { x = 1; } catch (RuntimeException e) { x = 2; }
        int y = x;
    }

    void assignedBeforeTry() {
        int x = 0;
        try { x = 1; } catch (RuntimeException e) { int y = x; } finally { int z = x; }
    }

    int abruptFinally() {
        final int x;
        try { return 1; } finally { x = 2; }
    }
}
