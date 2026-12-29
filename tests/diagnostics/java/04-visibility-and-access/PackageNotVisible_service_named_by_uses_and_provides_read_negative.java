//! tests: J04003 qualified-service-of-module-read
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4f295eb5d141f1f
// ===== file: m/impl/Task.java =====
package impl;

public class Task implements Runnable {
    public void run() {}
}
// ===== file: m/module-info.java =====
// Module `m` reads `java.sql`, so its directives name the service by its
// qualified name.
module m {
    requires java.sql;
    uses java.sql.Driver;
    provides java.lang.Runnable with impl.Task;
}
