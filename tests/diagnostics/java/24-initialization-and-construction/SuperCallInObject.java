//! tests: J24014 super-call-in-patched-java-base-object
//! verdict: javac 27.0.1.1 reject h=4f5d7d3d56df7a29 compiler.err.no.superclass@8:9
// ===== file: patchmodule/java.base/java/lang/Object.java =====
package java.lang;

class Object {
    public Object() {
        super();
        //~^ J24014 super-call-in-patched-java-base-object
    }
}
