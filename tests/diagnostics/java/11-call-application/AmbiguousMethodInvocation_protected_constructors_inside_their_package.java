//! verdict: javac 27.0.1.1 reject h=e953da4005528461 compiler.err.ref.ambiguous@19:16
// ===== file: work/Failure.java =====
package work;

public class Failure extends Exception {
    protected Failure(String message) {
        super(message);
    }

    public Failure(Throwable cause) {
        super(cause);
    }
}
// ===== file: work/Tasks.java =====
package work;

class Tasks {
    static Failure failure() {
        return new Failure(null);
            // ^^^^^^^^^^^^^^^^^ J11006 protected-constructors-inside-their-package
    }
}
