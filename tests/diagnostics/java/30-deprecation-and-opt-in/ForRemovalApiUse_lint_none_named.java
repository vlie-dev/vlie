//! release: 25
//! options: -Xlint:none -Xlint:removal
//! verdict: javac 25.0.5 accept h=83afb378154bbadf compiler.warn.has.been.deprecated.for.removal@6:15
class Workers {
    void stop(Thread thread) {
        thread.stop();
        //~^ J30001 named-after-lint-none
    }
}
