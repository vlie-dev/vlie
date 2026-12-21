//! options: -Xlint:none -Xlint:removal
//! verdict: javac 25.0.5 accept h=da5faf2c00274ccf compiler.warn.has.been.deprecated.for.removal@5:15
class Workers {
    void stop(Thread thread) {
        thread.stop();
        //~^ J30001 named-after-lint-none
    }
}
