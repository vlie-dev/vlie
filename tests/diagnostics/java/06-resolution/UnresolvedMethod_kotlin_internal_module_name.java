//! kotlin-module-name: core-lib
//! verdict: javac 27.0.1.1 reject h=af0184f287993682 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@11:10
// ===== file: Sample.kt =====
class Sample(internal var count: Int) {
    internal fun echo(): Int = count
    fun ordinary(): Int = count
}
// ===== file: Calls.java =====
class Calls {
    void use(Sample x) {
        x.echo();
     // ^^^^^^^^ J06005 method-missing-on-source-type
        x.echo$core_lib();
        x.getCount$core_lib();
        x.setCount$core_lib(1);
        x.ordinary();
    }
}
