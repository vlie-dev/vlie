//! tests: J24014 super-call-in-object-below-release-9
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=817437ccbc492d93 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.err.no.superclass@10:9
// ===== file: java/lang/Object.java =====
package java.lang;

public class Object {
    public Object() {
        super();
        //~^ J24014 super-call-in-object-below-release-9
    }
}
