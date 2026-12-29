//! release: 25
//! tests: J30001 call-of-member-for-removal
//! verdict: javac 25.0.5 accept h=df8ceb233399d9ff compiler.warn.has.been.deprecated.for.removal@6:15 compiler.warn.has.been.deprecated.for.removal@8:29 compiler.warn.has.been.deprecated.for.removal@14:15
class Workers {
    void stop(Thread thread) {
        thread.stop();
        //~^ J30001 call-of-member-for-removal
        Runtime.getRuntime().runFinalization();
        //~^ J30001 call-of-member-for-removal
    }

    @Deprecated
    void old(Thread thread) {
        thread.stop();
        //~^ J30001 call-of-member-for-removal
    }
}
