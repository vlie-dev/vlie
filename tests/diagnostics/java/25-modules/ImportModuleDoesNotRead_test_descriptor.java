//! tests: J25012 test-descriptor-lacks-requires
//! verdict: javac 27.0.1.1 reject h=6ad47d155a8c3af3 compiler.err.import.module.does.not.read@21:1
// ===== file: m/module-info.java =====
// MODULE: :main ->
module m {
    requires java.sql;
    exports p;
}
// ===== file: m/p/A.java =====
// MODULE: :main ->
package p;
public class A {}
// ===== file: test/m/module-info.java =====
// MODULE: :test -> :main
module m {
    opens p;
}
// ===== file: test/m/p/ATest.java =====
// MODULE: :test -> :main
package p;
import module java.sql;
//~^ J25012 test-descriptor-lacks-requires
class ATest {}
