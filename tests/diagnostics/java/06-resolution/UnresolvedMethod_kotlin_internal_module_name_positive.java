//! kotlin-module-name: core-lib
//! expect: none
//! tests: J06005 kotlin-internal-module-name
//! verdict: javac 27.0.1.1 accept h=2efa80dc9d40b7a8
// ===== file: Sample.kt =====
class Sample(internal var count: Int) {
    internal fun echo(): Int = count
}
// ===== file: Calls.java =====
class Calls {
    void use(Sample x) {
        x.echo$core_lib();
        x.getCount$core_lib();
        x.setCount$core_lib(1);
    }
}
