//! tests: J24014 object-outside-java-base
//! verdict: javac 27.0.1.1 reject h=68774ee9f4d22fe4 compiler.err.package.in.other.module@4:1
// ===== file: java/lang/Object.java =====
package java.lang;
//~^ J25016 jdk-package-in-unnamed-module

class Object {
    public Object() {
        super();
    }
}
