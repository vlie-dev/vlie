//! tests: J04001 enclosing-field-beside-private-superclass-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3eeb2e61f5704dfb
// The superclass's private `LOG` isn't inherited, so the name resolves to
// the enclosing class's `LOG`, as javac's `Resolve.findVar` passes over the
// access error `Resolve.findField` returns for the enclosing scope.
// ===== file: p/AbstractLifeCycle.java =====
package p;

public abstract class AbstractLifeCycle {
    private static final Object LOG = new Object();
}
// ===== file: p/Internals.java =====
package p;

class Internals {
    private static final String LOG = "x";

    static class LifeCycle extends AbstractLifeCycle {
        void doStop() {
            if (LOG.isEmpty()) LOG.length();
        }
    }
}
