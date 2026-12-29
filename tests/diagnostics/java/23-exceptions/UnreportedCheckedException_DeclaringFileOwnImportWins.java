//! tests: J23001 throws-resolved-in-declaring-file
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bafc16898fcf8305
// ===== file: custom/InstantiationException.java =====
package custom;
public class InstantiationException extends RuntimeException {}
// ===== file: custom/Thing.java =====
package custom;
public class Thing {
    public void make() throws InstantiationException {}
}
// ===== file: Main.java =====
import custom.Thing;
class Main {
    void use(Thing t) {
        t.make();
    }
}
