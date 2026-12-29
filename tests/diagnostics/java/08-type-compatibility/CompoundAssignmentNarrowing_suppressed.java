//! tests: J08012 suppressed
//! xlint: lossy-conversions
//! verdict: javac 27.0.1.1 accept h=f3a3e5f8426289da compiler.warn.possible.loss.of.precision@12:14 compiler.warn.possible.loss.of.precision@16:14
class CompoundAssignmentNarrowingSuppressed {
    @SuppressWarnings("lossy-conversions")
    void byCategory(byte b, long n) {
        b += n;
    }

    @SuppressWarnings("J08012")
    void byCode(byte b, long n) {
        b += n;
    }

    void visible(byte b, long n) {
        b += n;
//           ^ J08012 suppressed
    }
}
