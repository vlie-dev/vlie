//! tests: J06001 qualifier-chain-through-inaccessible-field
//! verdict: javac 27.0.1.1 reject h=92d59f70174edfab compiler.err.doesnt.exist@19:23
// `LOG` heads a qualifier that is itself qualified, which javac reads as
// a variable, a type or a package, so the superclass's private `LOG` yields
// no access error and `LOG` is a package that doesn't exist
// (`Attr.visitSelect`, `Resolve.findIdentInternal`).
// ===== file: p/AbstractLifeCycle.java =====
package p;

public abstract class AbstractLifeCycle {
    private static final String LOG = "a";
}
// ===== file: p/Internals.java =====
package p;

class Internals {
    static class LifeCycle extends AbstractLifeCycle {
        int doStop() {
            return LOG.value.length();
            //~^ J06001 qualifier-chain-through-inaccessible-field
        }
    }
}
