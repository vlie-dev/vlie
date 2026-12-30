//! tests: J33002 a-warning-on-by-default
//! options: -Werror
//! compilation: J33002
//! verdict: javac 27.0.1.1 reject h=c513cbf82518dbd0 compiler.err.warnings.and.werror@0:0 compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class@7:9
class WarningsWithWerrorDefault {
    void m(Integer lock) {
        synchronized (lock) { //~ J32001
        }
    }
}
