//! tests: J14024 local-class-of-a-sealed-interface
//! varies: local interface and record declarations, and the first sealed superinterface
//! verdict: javac 27.0.1.1 reject h=e20d4414b940b775 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@8:9 compiler.err.local.classes.cant.extend.sealed(compiler.misc.local,-)@9:9
sealed interface S permits Host {}
sealed interface T permits Host {}
final class Host implements S, T {
    void body() {
        interface Local extends S, T {} //~ J14024
        record R() implements S, T {} //~ J14024
    }
}
