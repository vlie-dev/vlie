//! tests: J25019 test-descriptor-provides-without-exporting
//! verdict: javac 27.0.1.1 accept h=2463fa50fbbbcc12 compiler.warn.service.provided.but.not.exported.or.used@27:5
// ===== file: m/module-info.java =====
// MODULE: :main ->
module m {
    exports p;
}
// ===== file: m/p/Codec.java =====
// MODULE: :main ->
package p;

public interface Codec {}
// ===== file: m/p/Plain.java =====
// MODULE: :main ->
package p;

public class Plain implements Codec {}
// ===== file: test/m/p/PlainTest.java =====
// MODULE: :test -> :main
package p;

class PlainTest {}
// ===== file: test/m/module-info.java =====
// MODULE: :test -> :main
module m {
    opens p;
    provides p.Codec with p.Plain;
    //~^ J25019 test-descriptor-provides-without-exporting
}
