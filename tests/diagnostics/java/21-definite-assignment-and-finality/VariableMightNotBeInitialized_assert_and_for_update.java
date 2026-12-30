//! verdict: javac 27.0.1.1 reject h=4f9056e606f9750b compiler.err.var.might.not.have.been.initialized@9:16 compiler.err.var.might.not.have.been.initialized@19:34 compiler.err.var.might.not.have.been.initialized@23:37 compiler.err.var.might.be.assigned.in.loop@42:17 compiler.err.var.might.not.have.been.initialized@51:20 compiler.err.var.might.not.have.been.initialized@53:32
import java.io.Closeable;

/** JLS 16.2.10 and 16.2.12: what an `assert` or a `continue` leaves out. */
class T {
    int disabledAssertionsAssignNothing() {
        int x;
        assert (x = 1) > 0;
        return x; //~ J21001
    }
    int theMessageFollowsTheCondition() {
        int x;
        assert (x = 1) > 0 : "x is " + x;
        x = 2;
        return x;
    }
    void theMessageReads(int n) {
        int y;
        assert n > 0 : "y is " + y; //~ J21001
    }
    void continueRunsTheUpdate() {
        int next;
        for (int i = 0; i < 10; i = next) { //~ J21001
            if (i > 5) {
                continue;
            }
            next = i + 1;
        }
    }
    void assignedBeforeEachContinue() {
        int next;
        for (int i = 0; i < 10; i = next) {
            next = i + 1;
            if (i > 5) {
                continue;
            }
            next++;
        }
    }
    void theUpdateRepeats(boolean b) {
        final int once;
        for (;; once = 1) { //~ J21003
            if (b) break;
        }
    }
    int resourcesOpenInOrder() throws java.io.IOException {
        int a, b;
        try (Closeable r = open(a = 1); Closeable s = open(b = 2)) {
            return a + b;
        } catch (IllegalStateException e) {
            return a; //~ J21001
        } finally {
            System.out.println(b); //~ J21001
        }
    }
    static Closeable open(int n) { return () -> {}; }
}
