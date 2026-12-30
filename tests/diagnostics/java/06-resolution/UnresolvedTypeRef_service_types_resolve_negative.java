//! tests: J06007 service-types-resolve
//! tests: J06001 service-qualifier-is-a-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f99f72f95a99f822
// ===== file: m/p/Task.java =====
package p;

public class Task implements Runnable {
    public void run() {}
}
// ===== file: m/module-info.java =====
import java.sql.Driver;

module m {
    requires java.sql;
    uses Driver;
    uses java.lang.Thread.UncaughtExceptionHandler;
    uses javax.sql.DataSource;
    provides java.lang.Runnable with p.Task;
}
