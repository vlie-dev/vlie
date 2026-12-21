//! tests: J24014 object-constructor-without-super-call
//! expect: none
//! verdict: javac 25.0.5 accept h=e3f954ba649875e3
// ===== file: patchmodule/java.base/java/lang/Object.java =====
package java.lang;

public class Object {
    public Object() {
        this(0);
    }

    Object(int ignored) {
    }
}
