//! xlint: restricted,divzero
//! verdict: javac 25.0.5 accept h=7a782de38342f378 compiler.warn.sun.proprietary@6:17 compiler.warn.restricted.method@7:15 compiler.warn.div.zero@8:38 compiler.warn.sun.proprietary@14:17 compiler.warn.restricted.method@16:15
class InternalProprietaryApiUse_suppressed_by_eclipse {
    @SuppressWarnings("restriction")
    int suppressedProprietaryAndRestricted(int x) {
        sun.misc.Unsafe u = null;
        System.loadLibrary("demo");
        return (u == null ? x : 1) / 0;
        //                           ^ J32002
    }

    @SuppressWarnings("Restriction")
    void wrongCaseStillReports() {
        sun.misc.Unsafe u = null;
        //      ^^^^^^^ J30003
        System.loadLibrary("demo");
        //    ^^^^^^^^^^^^ J30004
    }
}
