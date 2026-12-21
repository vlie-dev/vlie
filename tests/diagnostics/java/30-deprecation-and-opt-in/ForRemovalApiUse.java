//! tests: J30001 call-of-member-for-removal
//! verdict: javac 25.0.5 accept h=c382cf324c40e58d compiler.warn.has.been.deprecated.for.removal@5:15 compiler.warn.has.been.deprecated.for.removal@7:29 compiler.warn.has.been.deprecated.for.removal@13:15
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
