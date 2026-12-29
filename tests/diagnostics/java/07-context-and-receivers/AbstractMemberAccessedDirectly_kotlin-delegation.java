//! tests: J07005 kotlin-delegation
//! tests: J13008 kotlin-delegation
//! expect: none
//! kotlin-module-name: models
//! verdict: javac 27.0.1.1 accept h=8409a3cceb3a1288
// ===== file: Base.kt =====
interface Contract { fun convert(n: Int): Int }
abstract class Base(d: Contract) : Contract by d
// ===== file: D.java =====
class D extends Base {
    D(Contract d) { super(d); }
    int use(int n) { return super.convert(n); }
}
