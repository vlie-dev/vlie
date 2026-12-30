//! tests: J04001 private-field-hiding-inherited-field
//! verdict: javac 27.0.1.1 reject h=c83d85001863d86f compiler.err.report.access@26:24 compiler.err.report.access@28:13
// A superclass's private field hides the protected field its own
// superclass declares, so a subclass inherits neither, and with no other
// field of the name in scope a simple name, read on its own or as the
// qualifier of a call, is javac's access error on the private field
// (`Resolve.findField`, `Resolve.findIdentInternal`).
// ===== file: p/Base.java =====
package p;

public class Base {
    protected String log = "base";
}
// ===== file: p/AbstractLifeCycle.java =====
package p;

public abstract class AbstractLifeCycle extends Base {
    private static final String log = "life";
}
// ===== file: p/Internals.java =====
package p;

class Internals {
    static class LifeCycle extends AbstractLifeCycle {
        void doStop() {
            Object o = log;
            //~^ J04001 private-field-hiding-inherited-field
            log.hashCode();
            //~^ J04001 private-field-hiding-inherited-field
        }
    }
}
