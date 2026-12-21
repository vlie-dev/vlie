//! tests: J24014 class-named-object-in-another-package
//! expect: none
//! verdict: javac 25.0.5 accept h=ca43c5e9191297e8
// ===== file: p/Object.java =====
package p;

public class Object {
    public Object() {
        super();
    }
}
