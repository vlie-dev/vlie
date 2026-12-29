//! tests: J30002 override-of-deprecated-method
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=ca0b435a77e5317d compiler.warn.has.been.deprecated@28:19 compiler.warn.has.been.deprecated@34:17
// A method that overrides a deprecated one uses it: the superclass's
// implementation, and a method of an interface the class implements.
// ===== file: lib/Monitor.java =====
package lib;

public abstract class Monitor {
    @Deprecated
    public String permission() {
        return "";
    }
}
// ===== file: lib/Step.java =====
package lib;

public interface Step {
    @Deprecated
    void perform();
}
// ===== file: Uses.java =====
import lib.Monitor;
import lib.Step;

class Admin extends Monitor implements Step {
    @Override
    public String permission() {
//                ^^^^^^^^^^ J30002 override-of-deprecated-method
        return "admin";
    }

    @Override
    public void perform() { }
//              ^^^^^^^ J30002 override-of-deprecated-method
}
