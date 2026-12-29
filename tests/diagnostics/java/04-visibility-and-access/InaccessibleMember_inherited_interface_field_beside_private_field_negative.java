//! tests: J04001 inherited-interface-field-beside-private-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bc1b6a93222d6e79
// The superclass's private `LOG` hides nothing on the path through the
// interface, so the class inherits the interface's `LOG`, as javac's
// `Resolve.findField` keeps a field found through an interface over the
// superclass's access error. jetty-util's `ResourceFactoryInternals.LifeCycle`.
// ===== file: c/AbstractLifeCycle.java =====
package c;

public abstract class AbstractLifeCycle {
    private static final Object LOG = new Object();
}
// ===== file: r/ResourceFactory.java =====
package r;

public interface ResourceFactory {
    String LOG = "factory";

    interface LifeCycle extends ResourceFactory {
    }
}
// ===== file: r/Internals.java =====
package r;

import c.AbstractLifeCycle;

class Internals {
    static class LifeCycle extends AbstractLifeCycle implements ResourceFactory.LifeCycle {
        void doStop() {
            if (LOG.isEmpty())
                LOG.length();
            String s = LOG;
        }
    }
}
