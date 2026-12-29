//! tests: J30003 suppressed-by-eclipse
//! tests: J30004 suppressed-by-eclipse
//! xlint: restricted,divzero
//! verdict: javac 27.0.1.1 accept h=7a782de38342f378 compiler.warn.sun.proprietary@8:17 compiler.warn.restricted.method@9:15 compiler.warn.div.zero@10:38 compiler.warn.sun.proprietary@16:17 compiler.warn.restricted.method@18:15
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
