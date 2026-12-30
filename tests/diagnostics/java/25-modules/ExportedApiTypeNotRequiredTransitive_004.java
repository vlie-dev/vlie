//! tests: J25023 jdk-module
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=ef89a98502a14c05 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.interface)@15:20 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.interface)@17:21
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import javax.sql.DataSource;

public class Api {
    public java.sql.Connection connection() { return null; }
    //~^ J25023 jdk-module
    public void use(DataSource source) {}
    //~^ J25023 jdk-module
}
